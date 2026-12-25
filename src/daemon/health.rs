use std::io::{self, ErrorKind};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::DaemonStatus;
use crate::config::Config;
use crate::discord::worker::WorkerStatus;
use crate::domain::agent::PresenceSnapshot;
use crate::domain::formatter::{format_activity, resolve_project_label};
use crate::fsutil;

pub const HEALTH_SCHEMA_VERSION: u32 = 1;
pub const HEALTH_REFRESH_MAX_SECS: u64 = 15;
const HEALTH_STALE_MIN_SECS: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthAgent {
    pub id: String,
    pub display_name: String,
    pub status: String,
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonHealth {
    pub schema_version: u32,
    pub pid: u32,
    pub daemon_start_time: u64,
    pub updated_at: u64,
    pub discord_connected: bool,
    pub last_error: Option<String>,
    pub last_sync_at: Option<u64>,
    pub config_loaded_ok: bool,
    pub config_error: Option<String>,
    pub agents_count: usize,
    pub privacy_mode: bool,
    pub activity_details: Option<String>,
    pub activity_state: Option<String>,
    pub agents: Vec<HealthAgent>,
}

pub struct HealthInputs<'a> {
    pub pid: u32,
    pub daemon_started_at: u64,
    pub session_start: u64,
    pub now: u64,
    pub worker_status: &'a WorkerStatus,
    pub config: &'a Config,
    pub config_error: Option<String>,
    pub snapshot: &'a PresenceSnapshot,
}

impl DaemonHealth {
    pub fn from_inputs(input: HealthInputs<'_>) -> Self {
        let agents = input
            .snapshot
            .agents
            .iter()
            .map(|a| HealthAgent {
                id: a.id.clone(),
                display_name: a.display_name.clone(),
                status: a.status.label().to_string(),
                project: resolve_project_label(a.project.as_deref(), None, input.config),
            })
            .collect();

        let activity = format_activity(input.snapshot, input.config, input.session_start);
        Self {
            schema_version: HEALTH_SCHEMA_VERSION,
            pid: input.pid,
            daemon_start_time: input.daemon_started_at,
            updated_at: input.now,
            discord_connected: input.worker_status.connected,
            last_error: input
                .config_error
                .clone()
                .or_else(|| input.worker_status.last_error.clone()),
            last_sync_at: input.worker_status.last_sync_at,
            config_loaded_ok: input.config_error.is_none(),
            config_error: input.config_error,
            agents_count: input.snapshot.agents.len(),
            privacy_mode: input.config.privacy_mode,
            activity_details: activity.as_ref().map(|a| a.details.clone()),
            activity_state: activity.as_ref().map(|a| a.state.clone()),
            agents,
        }
    }
}

pub fn write_health_to(path: &Path, health: &DaemonHealth) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(health)
        .map_err(|err| io::Error::new(ErrorKind::InvalidData, err))?;
    fsutil::write_atomic(path, &bytes)
}

pub fn read_health_from(path: &Path) -> Option<DaemonHealth> {
    let raw = std::fs::read_to_string(path).ok()?;
    let parsed: DaemonHealth = serde_json::from_str(&raw).ok()?;
    (parsed.schema_version == HEALTH_SCHEMA_VERSION).then_some(parsed)
}

pub fn should_write_health(last_written: Option<&DaemonHealth>, current: &DaemonHealth) -> bool {
    let Some(prev) = last_written else {
        return true;
    };
    let mut prev_fields = prev.clone();
    prev_fields.updated_at = current.updated_at;
    prev_fields != *current
        || current.updated_at.saturating_sub(prev.updated_at) >= HEALTH_REFRESH_MAX_SECS
}

fn is_health_stale(now: u64, updated_at: u64, poll_interval_secs: u64) -> bool {
    let threshold = poll_interval_secs
        .saturating_mul(3)
        .max(HEALTH_STALE_MIN_SECS);
    now.saturating_sub(updated_at) > threshold
}

pub fn apply_health_to_status(
    status: &mut DaemonStatus,
    health: Option<&DaemonHealth>,
    now: u64,
    poll_interval_secs: u64,
) {
    if !status.running {
        status.discord_connected = None;
        status.agents_count = None;
        status.unresponsive = false;
        return;
    }

    match health.filter(|h| Some(h.pid) == status.pid) {
        Some(h) => {
            status.discord_connected = Some(h.discord_connected);
            status.last_error = h.last_error.clone();
            status.last_sync_at = h.last_sync_at;
            status.config_loaded_ok = Some(h.config_loaded_ok);
            status.config_error = h.config_error.clone();
            status.agents_count = Some(h.agents_count);
            status.privacy_mode = h.privacy_mode;
            status.unresponsive = is_health_stale(now, h.updated_at, poll_interval_secs);
        }
        None => {
            status.discord_connected = None;
            status.agents_count = None;
            status.unresponsive = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::agent::{AgentStatus, DetectedAgent};

    fn sample_snapshot() -> PresenceSnapshot {
        PresenceSnapshot {
            agents: vec![DetectedAgent {
                id: "claude".into(),
                display_name: "Claude Code".into(),
                asset_key: "claude".into(),
                status: AgentStatus::Working,
                project: Some("client-secret".into()),
                branch: Some("feat/acme".into()),
                cwd: Some("/home/alice/clients/client-secret".into()),
                pid: 321,
                activity_score: 0,
                last_active_age_secs: Some(0),
                start_time: 100,
            }],
            primary_index: Some(0),
            timestamp: 1_000,
        }
    }

    fn inputs<'a>(
        config: &'a Config,
        snapshot: &'a PresenceSnapshot,
        ws: &'a WorkerStatus,
    ) -> HealthInputs<'a> {
        HealthInputs {
            pid: 4242,
            daemon_started_at: 900,
            session_start: 900,
            now: 1_000,
            worker_status: ws,
            config,
            config_error: None,
            snapshot,
        }
    }

    #[test]
    fn health_never_leaks_cwd_or_masked_project_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        let cfg = Config {
            privacy_mode: true,
            ..Config::default()
        };
        let snapshot = sample_snapshot();
        let ws = WorkerStatus {
            connected: true,
            last_error: None,
            last_sync_at: Some(995),
            assets_unavailable: false,
        };
        let h = DaemonHealth::from_inputs(inputs(&cfg, &snapshot, &ws));
        assert!(h.discord_connected);
        assert!(h.config_loaded_ok);
        assert_eq!(h.agents_count, 1);
        assert_eq!(h.activity_state.as_deref(), Some("in a private project"));
        assert_eq!(h.agents[0].project.as_deref(), Some("a private project"));

        write_health_to(&path, &h).unwrap();
        let loaded = read_health_from(&path).unwrap();
        assert_eq!(loaded, h);

        let json = std::fs::read_to_string(&path).unwrap();
        assert!(
            !json.contains("client-secret"),
            "leaked project name: {json}"
        );
        assert!(!json.contains("/home/alice"), "leaked cwd: {json}");
        assert!(!json.contains("\"cwd\""), "serialized cwd key: {json}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn should_write_coalesces_unchanged_health_but_refreshes_by_ttl() {
        let cfg = Config::default();
        let snapshot = sample_snapshot();
        let ws = WorkerStatus::default();
        let h = DaemonHealth::from_inputs(inputs(&cfg, &snapshot, &ws));
        assert!(should_write_health(None, &h));

        let mut later = h.clone();
        later.updated_at += 5;
        assert!(!should_write_health(Some(&h), &later));

        let mut ttl = h.clone();
        ttl.updated_at += HEALTH_REFRESH_MAX_SECS;
        assert!(should_write_health(Some(&h), &ttl));

        let mut changed = h.clone();
        changed.discord_connected = true;
        changed.updated_at += 1;
        assert!(should_write_health(Some(&h), &changed));
    }

    #[test]
    fn merge_status_ignores_foreign_pid_flags_stale_and_handles_stopped_daemon() {
        let cfg = Config::default();
        let snapshot = sample_snapshot();
        let ws = WorkerStatus {
            connected: true,
            last_error: None,
            last_sync_at: Some(998),
            assets_unavailable: false,
        };
        let mut h = DaemonHealth::from_inputs(inputs(&cfg, &snapshot, &ws));

        let mut st = base_status(Some(4242), true);
        apply_health_to_status(&mut st, Some(&h), 1_005, 5);
        assert_eq!(st.discord_connected, Some(true));
        assert!(!st.unresponsive);
        assert_eq!(st.last_sync_at, Some(998));

        // Different daemon PID: stale file from an older run must not be attributed.
        h.pid = 9999;
        let mut st_other = base_status(Some(4242), true);
        apply_health_to_status(&mut st_other, Some(&h), 1_005, 5);
        assert_eq!(st_other.discord_connected, None);
        assert!(!st_other.unresponsive);

        // Stale snapshot for matching PID flags unresponsive.
        h.pid = 4242;
        let mut st_stale = base_status(Some(4242), true);
        apply_health_to_status(&mut st_stale, Some(&h), 1_000 + 60, 5);
        assert!(st_stale.unresponsive);

        // Daemon not running: do not report live Discord connection from leftover file.
        let mut stopped = base_status(None, false);
        apply_health_to_status(&mut stopped, Some(&h), 1_005, 5);
        assert_eq!(stopped.discord_connected, None);
        assert!(!stopped.unresponsive);
    }

    fn base_status(pid: Option<u32>, running: bool) -> super::super::DaemonStatus {
        super::super::DaemonStatus {
            running,
            pid,
            config_path: "/cfg/config.toml".into(),
            pid_path: "/state/agent-presence.pid".into(),
            client_id_configured: true,
            privacy_mode: false,
            discord_connected: None,
            last_error: None,
            last_sync_at: None,
            config_loaded_ok: Some(true),
            config_error: None,
            agents_count: None,
            unresponsive: false,
        }
    }
}
