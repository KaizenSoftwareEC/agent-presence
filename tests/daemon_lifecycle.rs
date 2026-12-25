#![cfg(unix)]

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn spawn_daemon_run(config_dir: &Path, state_dir: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_agent-presence"))
        .arg("run")
        .env("AGENT_PRESENCE_CONFIG_DIR", config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", state_dir)
        .env("AGENT_PRESENCE_IPC_DISABLED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn daemon run")
}

fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    condition()
}

#[test]
fn second_run_is_rejected_and_stop_is_graceful() {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    let state_dir = dir.path().join("state");

    let mut daemon = spawn_daemon_run(&config_dir, &state_dir);
    let pid_path = state_dir.join("agent-presence.pid");
    let pid_file_ready = wait_until(Duration::from_secs(5), || {
        std::fs::read_to_string(&pid_path)
            .map(|s| s.contains(&daemon.id().to_string()))
            .unwrap_or(false)
    });
    assert!(pid_file_ready, "daemon did not write PID file in time");

    let second = Command::new(env!("CARGO_BIN_EXE_agent-presence"))
        .arg("run")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .env("AGENT_PRESENCE_IPC_DISABLED", "1")
        .output()
        .expect("run second daemon");
    assert!(!second.status.success(), "second daemon run must fail");
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(
        stderr.contains("already running"),
        "unexpected stderr: {stderr}"
    );

    let status_out = Command::new(env!("CARGO_BIN_EXE_agent-presence"))
        .arg("status")
        .arg("--json")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .env("AGENT_PRESENCE_IPC_DISABLED", "1")
        .output()
        .unwrap();
    assert!(status_out.status.success());
    let status_json: serde_json::Value = serde_json::from_slice(&status_out.stdout).unwrap();
    assert_eq!(status_json["running"], true);
    assert_eq!(status_json["pid"], daemon.id());

    let stop_out = Command::new(env!("CARGO_BIN_EXE_agent-presence"))
        .arg("stop")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .env("AGENT_PRESENCE_IPC_DISABLED", "1")
        .output()
        .expect("stop daemon");
    assert!(
        stop_out.status.success(),
        "stop failed: {:?}",
        String::from_utf8_lossy(&stop_out.stderr)
    );

    let exited = wait_until(Duration::from_secs(5), || {
        daemon.try_wait().unwrap().is_some()
    });
    assert!(exited, "daemon process still alive after stop");
    let exit_status = daemon.try_wait().unwrap().unwrap();
    assert!(
        exit_status.success(),
        "daemon should exit cleanly on SIGTERM, got {exit_status}"
    );
    assert!(
        !pid_path.exists(),
        "PID file should be removed after graceful exit"
    );
}

#[test]
fn stop_ignores_and_cleans_stale_pid_file_for_foreign_process() {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let mut foreign = Command::new("sleep").arg("30").spawn().unwrap();
    let pid_path = state_dir.join("agent-presence.pid");
    std::fs::write(&pid_path, foreign.id().to_string()).unwrap();

    let stop_out = Command::new(env!("CARGO_BIN_EXE_agent-presence"))
        .arg("stop")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .env("AGENT_PRESENCE_IPC_DISABLED", "1")
        .output()
        .expect("stop with stale pid file");

    let foreign_alive = foreign.try_wait().unwrap().is_none();
    let _ = foreign.kill();
    let _ = foreign.wait();

    assert!(stop_out.status.success());
    assert!(
        foreign_alive,
        "stop must NOT kill an unrelated foreign process"
    );
    assert!(!pid_path.exists(), "stale PID file should be cleaned up");
}

#[test]
fn start_detached_creates_verified_daemon_and_second_start_is_noop() {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    let state_dir = dir.path().join("state");
    let exe = env!("CARGO_BIN_EXE_agent-presence");

    let first = Command::new(exe)
        .arg("start")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .env("AGENT_PRESENCE_IPC_DISABLED", "1")
        .output()
        .expect("start daemon");
    assert!(
        first.status.success(),
        "start failed: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let first_stdout = String::from_utf8_lossy(&first.stdout).to_string();

    let second = Command::new(exe)
        .arg("start")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .env("AGENT_PRESENCE_IPC_DISABLED", "1")
        .output()
        .expect("second start");
    assert!(second.status.success());
    assert!(
        String::from_utf8_lossy(&second.stdout).contains("already running"),
        "expected already running message, got {first_stdout} / {}",
        String::from_utf8_lossy(&second.stdout)
    );

    let stop = Command::new(exe)
        .arg("stop")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .env("AGENT_PRESENCE_IPC_DISABLED", "1")
        .output()
        .expect("stop detached");
    assert!(
        stop.status.success(),
        "stop failed: {}",
        String::from_utf8_lossy(&stop.stderr)
    );
    let gone = wait_until(Duration::from_secs(5), || {
        !state_dir.join("agent-presence.pid").exists()
    });
    assert!(gone);
}
