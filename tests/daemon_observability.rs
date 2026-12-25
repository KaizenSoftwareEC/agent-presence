#![cfg(unix)]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn daemon_writes_health_snapshot_and_persistent_logs_and_status_reports_them() {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    let state_dir = dir.path().join("state");
    let logs_dir = dir.path().join("custom-logs");
    let exe = env!("CARGO_BIN_EXE_agent-presence");

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    use std::process::Child;

    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(
        config_dir.join("config.toml"),
        "privacy_mode = true\npoll_interval_secs = 1\n",
    )
    .unwrap();

    let mut child = ChildGuard(
        Command::new(exe)
            .arg("run")
            .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
            .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
            .env("AGENT_PRESENCE_LOGS_DIR", &logs_dir)
            .env("AGENT_PRESENCE_IPC_DISABLED", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );

    let health_path = state_dir.join("status.json");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut health_json = serde_json::Value::Null;
    while Instant::now() < deadline {
        if let Ok(raw) = std::fs::read_to_string(&health_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if v["pid"] == child.0.id() {
                    health_json = v;
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        health_json["schema_version"], 1,
        "health file missing or invalid: {health_json}"
    );
    assert_eq!(health_json["pid"], child.0.id());
    assert_eq!(health_json["config_loaded_ok"], true);

    let status_out = Command::new(exe)
        .arg("status")
        .arg("--json")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .env("AGENT_PRESENCE_LOGS_DIR", &logs_dir)
        .output()
        .unwrap();
    assert!(status_out.status.success());
    let st: serde_json::Value = serde_json::from_slice(&status_out.stdout).unwrap();
    assert_eq!(st["running"], true);
    assert_eq!(st["unresponsive"], false);
    assert!(
        st.get("discord_connected").is_some(),
        "status JSON missing discord_connected: {st}"
    );
    assert_eq!(
        st["discord_connected"], false,
        "IPC disabled should report disconnected"
    );

    // Corrupt config.toml on disk; daemon must retain last valid config and report config_error.
    std::fs::write(config_dir.join("config.toml"), "privacy_mod = true\n").unwrap();
    let reload_deadline = Instant::now() + Duration::from_secs(4);
    let mut saw_config_error = false;
    while Instant::now() < reload_deadline {
        if let Ok(raw) = std::fs::read_to_string(&health_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if v["config_loaded_ok"] == false {
                    assert_eq!(
                        v["privacy_mode"], true,
                        "reload failure must keep previous privacy_mode=true"
                    );
                    assert!(v["config_error"]
                        .as_str()
                        .unwrap_or("")
                        .contains("privacy_mod"));
                    saw_config_error = true;
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        saw_config_error,
        "daemon did not report config reload error in status.json"
    );

    let stop = Command::new(exe)
        .arg("stop")
        .env("AGENT_PRESENCE_CONFIG_DIR", &config_dir)
        .env("AGENT_PRESENCE_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert!(stop.status.success());
    let _ = child.0.wait().unwrap();

    let log_files: Vec<_> = std::fs::read_dir(&logs_dir)
        .expect("logs dir must exist")
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(
        log_files.len(),
        1,
        "expected one rolling log file, got {log_files:?}"
    );
    let logs = std::fs::read_to_string(&log_files[0]).unwrap();
    assert!(
        logs.contains("agent-presence daemon started"),
        "missing start log: {logs}"
    );
    assert!(
        logs.contains("agent-presence daemon stopped"),
        "missing graceful stop log (guard flush): {logs}"
    );
    assert!(
        logs.contains("unknown field"),
        "config reload error should be logged: {logs}"
    );
    assert!(
        !logs.contains('\u{1b}'),
        "log file must not contain ANSI escape sequences"
    );
}
