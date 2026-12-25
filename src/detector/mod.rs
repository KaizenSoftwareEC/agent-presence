pub mod git;
pub mod process;

use std::time::{SystemTime, UNIX_EPOCH};

use crate::detector::process::ProcessDetector;
use crate::domain::agent::{DetectedAgent, PresenceSnapshot};
use crate::domain::catalog::AgentCatalog;

pub struct AgentDetector {
    process: ProcessDetector,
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
        }
    }

    pub fn detect(&mut self, catalog: &AgentCatalog) -> PresenceSnapshot {
        let agents = self.process.detect(catalog);
        let primary_index = select_primary_index(&agents);

        PresenceSnapshot {
            agents,
            primary_index,
            timestamp: unix_timestamp_secs(),
        }
    }
}

/// Selects the primary agent index, preferring the first `Working` agent,
/// otherwise falling back to the first detected agent.
pub fn select_primary_index(agents: &[DetectedAgent]) -> Option<usize> {
    if agents.is_empty() {
        return None;
    }

    agents.iter().position(|a| a.status.is_active()).or(Some(0))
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

    fn mk(id: &str, status: AgentStatus, pid: u32) -> DetectedAgent {
        DetectedAgent {
            id: id.into(),
            display_name: id.into(),
            asset_key: id.into(),
            status,
            project: None,
            cwd: None,
            pid,
        }
    }

    #[test]
    fn selects_first_working_agent() {
        let agents = vec![
            mk("claude", AgentStatus::Idle, 1),
            mk("agy", AgentStatus::Working, 2),
            mk("opencode", AgentStatus::Working, 3),
        ];
        assert_eq!(select_primary_index(&agents), Some(1));
    }

    #[test]
    fn falls_back_to_first_agent_when_all_idle() {
        let agents = vec![
            mk("claude", AgentStatus::Idle, 1),
            mk("codex", AgentStatus::Idle, 2),
        ];
        assert_eq!(select_primary_index(&agents), Some(0));
    }

    #[test]
    fn returns_none_when_empty() {
        assert_eq!(select_primary_index(&[]), None);
    }
}
