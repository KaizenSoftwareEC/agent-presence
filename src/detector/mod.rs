pub mod git;
pub mod process;

use std::cmp::Reverse;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::detector::process::ProcessDetector;
use crate::domain::agent::{DetectedAgent, PresenceSnapshot};
use crate::domain::catalog::AgentCatalog;

pub struct AgentDetector {
    process: ProcessDetector,
    primary_pid: Option<u32>,
}

impl Default for AgentDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentDetector {
    pub fn new() -> Self {
        Self {
            process: ProcessDetector::new(),
            primary_pid: None,
        }
    }

    /// Performs two process refreshes separated by `sample_delay` so sysinfo's
    /// interval-based CPU usage has a reference sample in one-shot CLI calls.
    pub fn detect_warm(
        &mut self,
        catalog: &AgentCatalog,
        sample_delay: std::time::Duration,
    ) -> PresenceSnapshot {
        let _ = self.detect(catalog);
        std::thread::sleep(sample_delay);
        self.detect(catalog)
    }

    pub fn detect(&mut self, catalog: &AgentCatalog) -> PresenceSnapshot {
        let mut agents = self.process.detect(catalog);
        agents.sort_by_key(|a| a.pid);
        let primary_index = select_primary_sticky(&agents, self.primary_pid);
        self.primary_pid = primary_index.map(|idx| agents[idx].pid);

        PresenceSnapshot {
            agents,
            primary_index,
            timestamp: unix_timestamp_secs(),
        }
    }
}

/// Selects the primary agent index, prioritizing:
/// 1. Working agents over idle ones
/// 2. Live CPU activity over grace-window-only agents
/// 3. Higher combined CPU score (self + active children)
/// 4. Most recent activity timestamp (smallest age in seconds)
/// 5. Newest process start time (most recently opened tab/agent)
pub fn select_primary_index(agents: &[DetectedAgent]) -> Option<usize> {
    agents
        .iter()
        .enumerate()
        .max_by_key(|(_, a)| {
            (
                a.status.is_active(),
                a.activity_score > 0,
                a.activity_score,
                Reverse(a.last_active_age_secs.unwrap_or(u64::MAX)),
                a.start_time,
                Reverse(a.pid),
            )
        })
        .map(|(idx, _)| idx)
}

/// Sticky primary selection: keep the current primary while it is actively working so
/// instantaneous CPU fluctuations or sibling activity do not flip the icon/project back and forth.
pub fn select_primary_sticky(
    agents: &[DetectedAgent],
    previous_primary_pid: Option<u32>,
) -> Option<usize> {
    if let Some(prev_pid) = previous_primary_pid {
        if let Some(idx) = agents
            .iter()
            .position(|a| a.pid == prev_pid && a.status.is_active())
        {
            return Some(idx);
        }
    }
    select_primary_index(agents)
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::agent::AgentStatus;

    fn mk(
        id: &str,
        status: AgentStatus,
        pid: u32,
        activity_score: u32,
        last_active_age_secs: Option<u64>,
        start_time: u64,
    ) -> DetectedAgent {
        DetectedAgent {
            id: id.into(),
            display_name: id.into(),
            asset_key: id.into(),
            status,
            project: None,
            branch: None,
            cwd: None,
            pid,
            activity_score,
            last_active_age_secs,
            start_time,
        }
    }

    #[test]
    fn prefers_working_agent_with_highest_live_cpu() {
        let agents = vec![
            mk("agy", AgentStatus::Working, 1, 12, Some(0), 100),
            mk("claude", AgentStatus::Working, 2, 48, Some(0), 90),
            mk("opencode", AgentStatus::Idle, 3, 0, None, 200),
        ];
        assert_eq!(select_primary_index(&agents), Some(1));
    }

    #[test]
    fn prefers_most_recently_active_in_grace_window() {
        let agents = vec![
            mk("agy", AgentStatus::Working, 1, 0, Some(40), 100),
            mk("opencode", AgentStatus::Working, 2, 0, Some(5), 90),
        ];
        assert_eq!(select_primary_index(&agents), Some(1));
    }

    #[test]
    fn prefers_newest_agent_when_all_never_active() {
        let agents = vec![
            mk("agy", AgentStatus::Idle, 1, 0, None, 1000),
            mk("codex", AgentStatus::Idle, 2, 0, None, 5000),
        ];
        assert_eq!(select_primary_index(&agents), Some(1));
    }

    #[test]
    fn returns_none_when_empty() {
        assert_eq!(select_primary_index(&[]), None);
    }

    #[test]
    fn warm_detect_returns_sorted_snapshot_without_panic() {
        let catalog = AgentCatalog::builtin();
        let mut detector = AgentDetector::new();
        let snap = detector.detect_warm(&catalog, std::time::Duration::from_millis(2));
        let pids: Vec<u32> = snap.agents.iter().map(|a| a.pid).collect();
        let mut sorted = pids.clone();
        sorted.sort_unstable();
        assert_eq!(
            pids, sorted,
            "snapshot agents must be ordered deterministically by pid"
        );
    }
}
