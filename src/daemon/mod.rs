use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use thiserror::Error;
use tracing::{debug, info, warn};

use crate::config::Config;
use crate::detector::AgentDetector;
use crate::discord::DiscordIpcClient;
use crate::domain::catalog::AgentCatalog;
use crate::domain::formatter::{format_activity, DiscordActivity};

const MAX_BACKOFF_SECS: u64 = 60;
const HEARTBEAT_INTERVAL_SECS: u64 = 30;

#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("failed to manage PID file at {path}: {source}")]
    PidFile {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to install signal handler: {0}")]
    Signal(#[from] ctrlc::Error),
    #[error("failed to spawn detached daemon: {0}")]
    Spawn(std::io::Error),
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
}

struct PidGuard {
    path: PathBuf,
}

impl PidGuard {
    fn acquire(path: PathBuf) -> Result<Self, DaemonError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| DaemonError::PidFile {
                path: parent.display().to_string(),
                source,
            })?;
        }
        std::fs::write(&path, std::process::id().to_string()).map_err(|source| {
            DaemonError::PidFile {
                path: path.display().to_string(),
                source,
            }
        })?;
        Ok(Self { path })
    }
}

impl Drop for PidGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn read_pid() -> Option<u32> {
    let raw = std::fs::read_to_string(Config::pid_file_path()).ok()?;
    raw.trim().parse::<u32>().ok()
}

pub fn is_pid_alive(pid: u32) -> bool {
    let mut sys = System::new();
    let target = Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(target).is_some()
}

pub fn status() -> DaemonStatus {
    let pid = read_pid().filter(|&p| is_pid_alive(p));
    let config = Config::load().unwrap_or_default();

    DaemonStatus {
        running: pid.is_some(),
        pid,
        config_path: Config::config_file_path().display().to_string(),
        pid_path: Config::pid_file_path().display().to_string(),
        client_id_configured: config.effective_client_id().is_some(),
        privacy_mode: config.privacy_mode,
    }
}

pub fn start_detached() -> Result<Option<u32>, DaemonError> {
    if let Some(existing) = read_pid().filter(|&p| is_pid_alive(p)) {
        info!(pid = existing, "agent-presence daemon is already running");
        return Ok(None);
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

    let child = cmd.spawn().map_err(DaemonError::Spawn)?;
    Ok(Some(child.id()))
}

pub fn stop_daemon() -> Result<bool, DaemonError> {
    let pid_path = Config::pid_file_path();
    let Some(pid) = read_pid() else {
        let _ = std::fs::remove_file(&pid_path);
        return Ok(false);
    };

    if !is_pid_alive(pid) {
        let _ = std::fs::remove_file(&pid_path);
        return Ok(false);
    }

    let mut sys = System::new();
    let target = Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target]),
        true,
        ProcessRefreshKind::nothing(),
    );
    if let Some(proc_handle) = sys.process(target) {
        if !proc_handle.kill() {
            return Err(DaemonError::StopFailed(pid));
        }
    }

    // Give the OS a short window to reap the terminated process.
    for _ in 0..20 {
        if !is_pid_alive(pid) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let _ = std::fs::remove_file(&pid_path);
    Ok(true)
}

pub fn run_foreground() -> Result<(), DaemonError> {
    let (stop_tx, stop_rx) = mpsc::sync_channel::<()>(1);
    ctrlc::set_handler(move || {
        let _ = stop_tx.try_send(());
    })?;

    let _pid_guard = PidGuard::acquire(Config::pid_file_path())?;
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
    let mut client: Option<DiscordIpcClient> = None;
    let mut last_activity: Option<DiscordActivity> = None;
    let mut last_sync_at: u64 = 0;
    let mut session_start: Option<u64> = None;
    let mut reconnect_backoff_secs: u64 = 2;
    let mut next_connect_attempt: u64 = 0;
    let mut warned_missing_client_id = false;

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
        if snapshot.agents.is_empty() {
            session_start = None;
        } else if session_start.is_none() {
            session_start = Some(now);
        }

        let desired_activity = format_activity(&snapshot, &config, session_start.unwrap_or(now));

        let client_id = config.effective_client_id();
        let Some(client_id) = client_id else {
            if !warned_missing_client_id {
                warn!(
                    "no Discord Application ID configured; run `agent-presence config set-client-id <ID>` or set DISCORD_CLIENT_ID"
                );
                warned_missing_client_id = true;
            }
            if wait_for_stop(&stop_rx, Duration::from_secs(config.poll_interval_secs)) {
                break;
            }
            continue;
        };
        warned_missing_client_id = false;

        if client.is_none() && now >= next_connect_attempt {
            match DiscordIpcClient::connect(&client_id) {
                Ok(connected) => {
                    info!("connected to Discord IPC");
                    client = Some(connected);
                    last_activity = None;
                    last_sync_at = 0;
                    reconnect_backoff_secs = 2;
                }
                Err(err) => {
                    debug!(error = %err, backoff = reconnect_backoff_secs, "Discord IPC unavailable");
                    next_connect_attempt = now + reconnect_backoff_secs;
                    reconnect_backoff_secs = (reconnect_backoff_secs * 2).min(MAX_BACKOFF_SECS);
                }
            }
        }

        if let Some(ipc) = client.as_mut() {
            let needs_sync = desired_activity != last_activity
                || now.saturating_sub(last_sync_at) >= HEARTBEAT_INTERVAL_SECS;
            if needs_sync {
                let result = match desired_activity {
                    Some(ref activity) => ipc.set_activity(activity),
                    None => ipc.clear_activity(),
                };

                match result {
                    Ok(()) => {
                        debug!(?desired_activity, "updated Discord presence");
                        last_activity = desired_activity;
                        last_sync_at = now;
                    }
                    Err(err) => {
                        warn!(error = %err, "lost Discord IPC connection; will reconnect");
                        client = None;
                        last_activity = None;
                        last_sync_at = 0;
                        next_connect_attempt = now + reconnect_backoff_secs;
                        reconnect_backoff_secs = (reconnect_backoff_secs * 2).min(MAX_BACKOFF_SECS);
                    }
                }
            }
        }

        if wait_for_stop(&stop_rx, Duration::from_secs(config.poll_interval_secs)) {
            break;
        }
    }

    if let Some(mut ipc) = client {
        let _ = ipc.clear_activity();
        ipc.close();
    }

    info!("agent-presence daemon stopped");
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
