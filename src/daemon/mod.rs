mod health;

use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "macos"))]
use sysinfo::ProcessStatus;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use thiserror::Error;
use tracing::{debug, info, warn};

use crate::config::Config;
use crate::detector::AgentDetector;
use crate::discord::worker::DiscordWorker;
use crate::domain::catalog::AgentCatalog;
use crate::domain::formatter::format_activity;
use crate::domain::session::SessionTimer;
use crate::fsutil;
const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(3);
const STARTUP_READY_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("agent-presence daemon is already running")]
    AlreadyRunning,
    #[error("failed to manage PID/lock file at {path}: {source}")]
    PidFile {
        path: String,
        source: std::io::Error,
    },
    #[cfg(unix)]
    #[error("failed to install signal handler: {0}")]
    Signal(#[from] std::io::Error),
    #[cfg(windows)]
    #[error("failed to install signal handler: {0}")]
    Signal(#[from] ctrlc::Error),
    #[error("failed to spawn detached daemon: {0}")]
    Spawn(std::io::Error),
    #[error("daemon process exited immediately during startup (exit code {0:?})")]
    DaemonExitedEarly(Option<i32>),
    #[error("failed to resolve current executable path: {0}")]
    CurrentExe(std::io::Error),
    #[error("daemon process {0} did not terminate cleanly")]
    StopFailed(u32),
}

#[derive(Debug, Clone, Serialize)]
pub struct DaemonStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub config_path: String,
    pub pid_path: String,
    pub client_id_configured: bool,
    pub privacy_mode: bool,
    pub discord_connected: Option<bool>,
    pub last_error: Option<String>,
    pub last_sync_at: Option<u64>,
    pub config_loaded_ok: Option<bool>,
    pub config_error: Option<String>,
    pub agents_count: Option<usize>,
    pub unresponsive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PidFileInfo {
    pub pid: u32,
    pub start_time: Option<u64>,
}

#[derive(Debug)]
struct InstanceLock {
    _file: File,
    pid: u32,
    pid_path: PathBuf,
}

impl InstanceLock {
    fn acquire() -> Result<Self, DaemonError> {
        Self::acquire_paths(Config::lock_file_path(), Config::pid_file_path())
    }

    #[cfg(test)]
    fn acquire_in(dir: &Path) -> Result<Self, DaemonError> {
        Self::acquire_paths(dir.join("daemon.lock"), dir.join("agent-presence.pid"))
    }

    fn acquire_paths(lock_path: PathBuf, pid_path: PathBuf) -> Result<Self, DaemonError> {
        if let Some(parent) = lock_path.parent() {
            fsutil::create_private_dir_all(parent).map_err(|source| DaemonError::PidFile {
                path: parent.display().to_string(),
                source,
            })?;
        }

        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let file = options.open(&lock_path).map_err(|source| {
            if is_lock_contention(&source) {
                DaemonError::AlreadyRunning
            } else {
                DaemonError::PidFile {
                    path: lock_path.display().to_string(),
                    source,
                }
            }
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            // Safety: valid open file descriptor owned by `file`; flock is non-blocking here.
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let source = std::io::Error::last_os_error();
                return Err(if is_lock_contention(&source) {
                    DaemonError::AlreadyRunning
                } else {
                    DaemonError::PidFile {
                        path: lock_path.display().to_string(),
                        source,
                    }
                });
            }
        }

        let lock = Self {
            _file: file,
            pid: std::process::id(),
            pid_path,
        };
        let info = PidFileInfo {
            pid: lock.pid,
            start_time: current_process_start_time(lock.pid),
        };
        lock.write_info(&info)?;
        Ok(lock)
    }

    fn write_info(&self, info: &PidFileInfo) -> Result<(), DaemonError> {
        write_pid_file_to(&self.pid_path, info).map_err(|source| DaemonError::PidFile {
            path: self.pid_path.display().to_string(),
            source,
        })
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        if read_pid_info_from(&self.pid_path).is_some_and(|info| info.pid == self.pid) {
            let _ = fs::remove_file(&self.pid_path);
        }
    }
}

fn is_lock_contention(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::WouldBlock {
        return true;
    }
    matches!(err.raw_os_error(), Some(32) | Some(33))
}

fn write_pid_file_to(path: &Path, info: &PidFileInfo) -> std::io::Result<()> {
    let body = serde_json::to_string(info)
        .map_err(|err| std::io::Error::new(ErrorKind::InvalidData, err))?;
    fsutil::write_atomic(path, body.as_bytes())
}

fn read_pid_info_from(path: &Path) -> Option<PidFileInfo> {
    let raw = fs::read_to_string(path).ok()?;
    parse_pid_file(&raw)
}

fn parse_pid_file(raw: &str) -> Option<PidFileInfo> {
    let trimmed = raw.trim();
    if let Ok(pid) = trimmed.parse::<u32>() {
        return Some(PidFileInfo {
            pid,
            start_time: None,
        });
    }
    serde_json::from_str::<PidFileInfo>(trimmed).ok()
}

fn current_process_start_time(pid: u32) -> Option<u64> {
    let mut sys = System::new();
    refresh_target(&mut sys, pid);
    sys.process(Pid::from_u32(pid)).map(|p| p.start_time())
}

fn refresh_target(sys: &mut System, pid: u32) {
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
        true,
        ProcessRefreshKind::nothing(),
    );
}

fn is_process_alive_in(sys: &mut System, pid: u32) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = sys;
        is_macos_process_running(pid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        refresh_target(sys, pid);
        sys.process(Pid::from_u32(pid))
            .is_some_and(|p| p.status() != ProcessStatus::Zombie)
    }
}

#[cfg(target_os = "macos")]
fn is_macos_process_running(pid: u32) -> bool {
    // sysinfo's thread-info query fails on macOS zombies and falls back to treating
    // them as alive when check_if_alive is false; query BSD process status directly.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let written = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    written == size && info.pbi_status != libc::SZOMB
}

fn is_matching_daemon_process(
    process_name: &str,
    process_start_time: u64,
    expected_start_time: Option<u64>,
) -> bool {
    let lower = process_name.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    if stem != "agent-presence" {
        return false;
    }
    match expected_start_time {
        Some(expected) if expected != 0 => process_start_time == expected,
        _ => true,
    }
}

fn verified_daemon_alive(sys: &mut System, info: &PidFileInfo) -> bool {
    if !is_process_alive_in(sys, info.pid) {
        return false;
    }
    refresh_target(sys, info.pid);
    sys.process(Pid::from_u32(info.pid)).is_some_and(|p| {
        is_matching_daemon_process(&p.name().to_string_lossy(), p.start_time(), info.start_time)
    })
}

fn cleanup_stale_legacy_pid_file(sys: &mut System) {
    if let Some(legacy) = Config::legacy_pid_file_path() {
        if let Some(info) = read_pid_info_from(&legacy) {
            if !verified_daemon_alive(sys, &info) {
                let _ = fs::remove_file(&legacy);
            }
        }
    }
}

pub fn status() -> DaemonStatus {
    let mut sys = System::new();
    let pid = read_pid_info_from(&Config::pid_file_path())
        .filter(|info| verified_daemon_alive(&mut sys, info))
        .map(|info| info.pid);
    let (config, local_cfg_err) = crate::config::initial_config_from(Config::load());
    let poll_secs = config.poll_interval_secs;
    let mut status = DaemonStatus {
        running: pid.is_some(),
        pid,
        config_path: Config::config_file_path().display().to_string(),
        pid_path: Config::pid_file_path().display().to_string(),
        client_id_configured: config.effective_client_id().is_some(),
        privacy_mode: config.privacy_mode,
        discord_connected: None,
        last_error: local_cfg_err.clone(),
        last_sync_at: None,
        config_loaded_ok: Some(local_cfg_err.is_none()),
        config_error: local_cfg_err,
        agents_count: None,
        unresponsive: false,
    };

    let health_snapshot = health::read_health_from(&Config::status_file_path());
    health::apply_health_to_status(&mut status, health_snapshot.as_ref(), now_secs(), poll_secs);
    status
}

pub fn start_detached() -> Result<Option<u32>, DaemonError> {
    let mut sys = System::new();
    if let Some(existing) = read_pid_info_from(&Config::pid_file_path())
        .filter(|info| verified_daemon_alive(&mut sys, info))
    {
        info!(
            pid = existing.pid,
            "agent-presence daemon is already running"
        );
        return Ok(None);
    }
    cleanup_stale_legacy_pid_file(&mut sys);
    let pid_path = Config::pid_file_path();
    if let Some(stale) = read_pid_info_from(&pid_path) {
        if !verified_daemon_alive(&mut sys, &stale) {
            let _ = fs::remove_file(&pid_path);
        }
    }

    let exe = std::env::current_exe().map_err(DaemonError::CurrentExe)?;
    let mut cmd = Command::new(exe);
    cmd.arg("run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Safety: `setsid()` is async-signal-safe and detaches the daemon into its own session
        // so it survives when the spawning shell or terminal exits.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }

    let mut child = cmd.spawn().map_err(DaemonError::Spawn)?;
    let deadline = std::time::Instant::now() + STARTUP_READY_TIMEOUT;
    while std::time::Instant::now() < deadline {
        if let Some(exit_status) = child.try_wait().map_err(DaemonError::Spawn)? {
            return Err(DaemonError::DaemonExitedEarly(exit_status.code()));
        }
        if read_pid_info_from(&pid_path).is_some_and(|info| info.pid == child.id()) {
            return Ok(Some(child.id()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(Some(child.id()))
}

pub fn stop_daemon() -> Result<bool, DaemonError> {
    let pid_path = Config::pid_file_path();
    let mut sys = System::new();
    cleanup_stale_legacy_pid_file(&mut sys);

    let Some(info) = read_pid_info_from(&pid_path) else {
        let _ = fs::remove_file(&pid_path);
        return Ok(false);
    };

    if !verified_daemon_alive(&mut sys, &info) {
        let _ = fs::remove_file(&pid_path);
        return Ok(false);
    }

    terminate_graceful(&sys, info.pid).map_err(|_| DaemonError::StopFailed(info.pid))?;

    if wait_until_dead(&mut sys, info.pid, GRACEFUL_STOP_TIMEOUT) {
        let _ = fs::remove_file(&pid_path);
        return Ok(true);
    }

    warn!(
        pid = info.pid,
        "graceful shutdown timed out; escalating to hard kill"
    );
    if let Some(proc_handle) = sys.process(Pid::from_u32(info.pid)) {
        let _ = proc_handle.kill();
    }
    if !wait_until_dead(&mut sys, info.pid, Duration::from_secs(1)) {
        return Err(DaemonError::StopFailed(info.pid));
    }

    let _ = fs::remove_file(&pid_path);
    Ok(true)
}

#[cfg(unix)]
fn terminate_graceful(_sys: &System, pid: u32) -> std::io::Result<()> {
    // Safety: sending SIGTERM to a verified PID; no memory is dereferenced.
    let rc = unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    if rc == 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(err)
    }
}

#[cfg(windows)]
fn terminate_graceful(sys: &System, pid: u32) -> std::io::Result<()> {
    match sys.process(Pid::from_u32(pid)) {
        Some(proc_handle) if proc_handle.kill() => Ok(()),
        Some(_) => Err(std::io::Error::other("process kill request was rejected")),
        None => Ok(()),
    }
}

fn wait_until_dead(sys: &mut System, pid: u32, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if !is_process_alive_in(sys, pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !is_process_alive_in(sys, pid)
}

pub fn run_foreground() -> Result<(), DaemonError> {
    #[cfg(unix)]
    unsafe {
        // Restrict default permissions of daemon-created files to owner-only (0600/0700).
        libc::umask(0o077);
    }

    let _instance_lock = InstanceLock::acquire()?;
    let (stop_tx, stop_rx) = mpsc::sync_channel::<()>(1);

    #[cfg(unix)]
    let (_signal_handle, signal_thread) = {
        use std::sync::mpsc::TrySendError;
        let mut signals = signal_hook::iterator::Signals::new([libc::SIGINT, libc::SIGTERM])?;
        let handle = signals.handle();
        let thread = std::thread::spawn(move || {
            for _sig in signals.forever() {
                match stop_tx.try_send(()) {
                    Ok(()) | Err(TrySendError::Full(())) => {}
                    Err(TrySendError::Disconnected(())) => break,
                }
            }
        });
        (handle, thread)
    };

    #[cfg(windows)]
    {
        ctrlc::set_handler(move || {
            let _ = stop_tx.try_send(());
        })?;
    }

    info!(pid = std::process::id(), "agent-presence daemon started");

    let config_path = Config::config_file_path();
    let agents_path = Config::agents_file_path();
    let mut config_mtime = file_mtime(&config_path);
    let mut agents_mtime = file_mtime(&agents_path);
    let (mut config, mut config_error) = crate::config::initial_config_from(Config::load());
    if let Some(ref err) = config_error {
        warn!(error = %err, "failed to load config; using safe private defaults");
    }
    let mut catalog = AgentCatalog::load_with_overrides(&agents_path).unwrap_or_else(|err| {
        warn!(error = %err, "failed to load custom agents.toml; using built-ins");
        AgentCatalog::builtin()
    });

    let mut detector = AgentDetector::new();
    let mut worker: Option<DiscordWorker> = None;
    let mut active_client_id: Option<String> = None;
    let mut session_timer = SessionTimer::default();
    let mut warned_missing_client_id = false;
    let daemon_pid = std::process::id();
    let daemon_started_at = now_secs();
    let health_path = Config::status_file_path();
    let mut last_health: Option<health::DaemonHealth> = None;
    let mut last_health_error: Option<String> = None;

    loop {
        let current_config_mtime = file_mtime(&config_path);
        if current_config_mtime != config_mtime {
            config_mtime = current_config_mtime;
            config_error = crate::config::apply_config_reload(&mut config, Config::load());
            if let Some(ref err) = config_error {
                warn!(error = %err, "failed to reload config; keeping previous valid config");
            } else {
                debug!("reloaded config.toml");
            }
        }

        let current_agents_mtime = file_mtime(&agents_path);
        if current_agents_mtime != agents_mtime {
            agents_mtime = current_agents_mtime;
            match AgentCatalog::load_with_overrides(&agents_path) {
                Ok(loaded) => {
                    catalog = loaded;
                    debug!("reloaded agents.toml");
                }
                Err(err) => {
                    warn!(error = %err, "failed to reload custom agents.toml; keeping previous catalog");
                }
            }
        }

        let snapshot = detector.detect(&catalog);

        let now = now_secs();
        let session_start = session_timer.start_for(snapshot.primary(), now);
        let desired_activity = format_activity(&snapshot, &config, session_start);

        let client_id = config.effective_client_id();
        if client_id != active_client_id {
            if let Some(old) = worker.take() {
                old.shutdown();
            }
            if let Some(ref id) = client_id {
                worker = Some(DiscordWorker::spawn(id.clone()));
            }
            active_client_id = client_id.clone();
        }

        if let Some(ref w) = worker {
            w.sync(desired_activity.clone());
        } else if !warned_missing_client_id {
            warn!(
                "no Discord Application ID configured; run `agent-presence config set-client-id <ID>` or set DISCORD_CLIENT_ID"
            );
            warned_missing_client_id = true;
        }
        if client_id.is_some() {
            warned_missing_client_id = false;
        }

        let worker_status = worker.as_mut().map(|w| w.poll_status()).unwrap_or_default();
        let current_health = health::DaemonHealth::from_inputs(health::HealthInputs {
            pid: daemon_pid,
            daemon_started_at,
            session_start,
            now: now_secs(),
            worker_status: &worker_status,
            config: &config,
            config_error: config_error.clone(),
            snapshot: &snapshot,
        });
        if health::should_write_health(last_health.as_ref(), &current_health) {
            match health::write_health_to(&health_path, &current_health) {
                Ok(()) => {
                    last_health = Some(current_health);
                    last_health_error = None;
                }
                Err(err) => {
                    let msg = err.to_string();
                    if last_health_error.as_deref() != Some(msg.as_str()) {
                        warn!(error = %msg, "failed to write status.json health snapshot");
                        last_health_error = Some(msg);
                    }
                }
            }
        }

        if wait_for_stop(&stop_rx, Duration::from_secs(config.poll_interval_secs)) {
            break;
        }
    }

    if let Some(w) = worker.take() {
        w.shutdown();
    }

    info!("agent-presence daemon stopped");
    #[cfg(unix)]
    {
        _signal_handle.close();
        let _ = signal_thread.join();
    }
    Ok(())
}

fn wait_for_stop(rx: &mpsc::Receiver<()>, timeout: Duration) -> bool {
    matches!(
        rx.recv_timeout(timeout),
        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected)
    )
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_dir_prefers_persistent_data_over_cache() {
        let base = crate::config::state_dir_base_from(
            Some(PathBuf::from("/state")),
            Some(PathBuf::from("/local")),
            Some(PathBuf::from("/cache")),
        );
        assert_eq!(base, Some(PathBuf::from("/state")));

        let base = crate::config::state_dir_base_from(
            None,
            Some(PathBuf::from("/local")),
            Some(PathBuf::from("/cache")),
        );
        assert_eq!(base, Some(PathBuf::from("/local")));

        let base = crate::config::state_dir_base_from(None, None, Some(PathBuf::from("/cache")));
        assert_eq!(base, Some(PathBuf::from("/cache")));
    }

    #[test]
    fn parses_json_and_legacy_pid_files() {
        let info = parse_pid_file(r#"{"pid":4242,"start_time":123456}"#).unwrap();
        assert_eq!(info.pid, 4242);
        assert_eq!(info.start_time, Some(123456));

        let legacy = parse_pid_file("4242\n").unwrap();
        assert_eq!(legacy.pid, 4242);
        assert_eq!(legacy.start_time, None);

        assert!(parse_pid_file("not-a-pid").is_none());
        assert!(parse_pid_file("{}").is_none());
    }

    #[test]
    fn identity_check_rejects_foreign_names_and_reused_start_times() {
        assert!(is_matching_daemon_process("agent-presence", 100, Some(100)));
        assert!(is_matching_daemon_process(
            "Agent-Presence.exe",
            100,
            Some(100)
        ));
        assert!(is_matching_daemon_process("agent-presence", 100, None));

        assert!(!is_matching_daemon_process("postgres", 100, Some(100)));
        assert!(!is_matching_daemon_process("sleep", 100, None));
        assert!(!is_matching_daemon_process(
            "agent-presence",
            200,
            Some(100)
        ));
    }

    #[test]
    fn instance_lock_is_exclusive_until_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let first = InstanceLock::acquire_in(dir.path()).unwrap();
        let second = InstanceLock::acquire_in(dir.path()).unwrap_err();
        assert!(matches!(second, DaemonError::AlreadyRunning));
        drop(first);
        let third = InstanceLock::acquire_in(dir.path()).unwrap();
        drop(third);
    }

    #[test]
    fn pid_file_roundtrips_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("agent-presence.pid");
        let info = PidFileInfo {
            pid: 98765,
            start_time: Some(555),
        };
        write_pid_file_to(&path, &info).unwrap();
        assert_eq!(read_pid_info_from(&path), Some(info));
    }

    #[cfg(unix)]
    #[test]
    fn terminated_unreaped_child_is_not_considered_running() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut sys = System::new();
        assert!(is_process_alive_in(&mut sys, pid));

        // Safety: sending SIGKILL to our own spawned child PID to turn it into a zombie until reaped.
        unsafe {
            libc::kill(pid as libc::c_int, libc::SIGKILL);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline && is_process_alive_in(&mut sys, pid) {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            !is_process_alive_in(&mut sys, pid),
            "terminated child must not be reported running even before parent reaps it"
        );
        let status = child.wait().unwrap();
        assert!(!status.success());
        assert!(!is_process_alive_in(&mut sys, pid));
    }
}
