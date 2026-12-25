pub mod git;
pub mod herdr;
pub mod process;

use std::time::{SystemTime, UNIX_EPOCH};

use crate::detector::herdr::HerdrDetector;
use crate::detector::process::ProcessDetector;
use crate::domain::agent::{DetectedAgent, PresenceSnapshot, SourceKind};
use crate::domain::catalog::AgentCatalog;

pub struct CompositeDetector {
    herdr: HerdrDetector,
    process: ProcessDetector,
}

impl Default for CompositeDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl CompositeDetector {
    pub fn new() -> Self {
        Self {
            herdr: HerdrDetector::new(),
            process: ProcessDetector::new(),
        }
    }

    pub fn detect(&mut self, catalog: &AgentCatalog, prefer_herdr: bool) -> PresenceSnapshot {
        let herdr_agents = if prefer_herdr {
            self.herdr.detect(catalog)
        } else {
            None
        };
        let herdr_active = herdr_agents.is_some();
        let proc_agents = self.process.detect(catalog);

        let merged = merge_agents(herdr_agents.unwrap_or_default(), proc_agents);
        let primary_index = select_primary_index(&merged);

        PresenceSnapshot {
            agents: merged,
            primary_index,
            herdr_active,
            timestamp: unix_timestamp_secs(),
        }
    }
}

/// Merges Herdr-enriched agents and raw process agents, deduplicating entries that represent
/// the same agent in the same directory/project (or the same agent id when process CWD is unknown).
pub fn merge_agents(
    herdr_agents: Vec<DetectedAgent>,
    process_agents: Vec<DetectedAgent>,
) -> Vec<DetectedAgent> {
    let mut merged = herdr_agents;

    for proc_agent in process_agents {
        let duplicates_herdr = merged.iter().any(|existing| {
            existing.source == SourceKind::Herdr
                && existing.id == proc_agent.id
                && matches_same_location(existing, &proc_agent)
        });

        if !duplicates_herdr {
            merged.push(proc_agent);
        }
    }

    merged
}

fn matches_same_location(a: &DetectedAgent, b: &DetectedAgent) -> bool {
    match (&a.cwd, &b.cwd) {
        (Some(cwd_a), Some(cwd_b))
            if cwd_a.trim_end_matches(['/', '\\']) == cwd_b.trim_end_matches(['/', '\\']) =>
        {
            true
        }
        (_, None) => true,
        _ => match (&a.project, &b.project) {
            (Some(proj_a), Some(proj_b)) => proj_a.eq_ignore_ascii_case(proj_b),
            _ => false,
        },
    }
}

/// Selects the primary agent index using priority:
/// 1. Focused Herdr agent with active status (`Working` or `Blocked`)
/// 2. Any agent with active status (`Working` or `Blocked`)
/// 3. Focused Herdr agent
/// 4. First detected agent
pub fn select_primary_index(agents: &[DetectedAgent]) -> Option<usize> {
    if agents.is_empty() {
        return None;
    }

    agents
        .iter()
        .position(|a| a.source == SourceKind::Herdr && a.focused && a.status.is_active())
        .or_else(|| agents.iter().position(|a| a.status.is_active()))
        .or_else(|| {
            agents
                .iter()
                .position(|a| a.source == SourceKind::Herdr && a.focused)
        })
        .or(Some(0))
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
        cwd: Option<&str>,
        project: Option<&str>,
        focused: bool,
        source: SourceKind,
    ) -> DetectedAgent {
        DetectedAgent {
            id: id.into(),
            display_name: id.into(),
            asset_key: id.into(),
            status,
            project: project.map(Into::into),
            cwd: cwd.map(Into::into),
            workspace: None,
            focused,
            source,
            pid: None,
        }
    }

    #[test]
    fn deduplicates_process_matching_herdr_agent() {
        let herdr = vec![mk(
            "agy",
            AgentStatus::Working,
            Some("/home/user/repo"),
            Some("repo"),
            true,
            SourceKind::Herdr,
        )];
        let proc_list = vec![
            mk(
                "agy",
                AgentStatus::Idle,
                Some("/home/user/repo"),
                Some("repo"),
                false,
                SourceKind::Process,
            ),
            mk(
                "agy",
                AgentStatus::Idle,
                None,
                None,
                false,
                SourceKind::Process,
            ),
            mk(
                "opencode",
                AgentStatus::Working,
                Some("/home/user/other"),
                Some("other"),
                false,
                SourceKind::Process,
            ),
        ];

        let merged = merge_agents(herdr, proc_list);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].id, "agy");
        assert_eq!(merged[0].source, SourceKind::Herdr);
        assert_eq!(merged[1].id, "opencode");
        assert_eq!(merged[1].source, SourceKind::Process);
    }

    #[test]
    fn selects_primary_by_priority() {
        let agents = vec![
            mk(
                "claude",
                AgentStatus::Idle,
                None,
                None,
                false,
                SourceKind::Process,
            ),
            mk(
                "agy",
                AgentStatus::Working,
                None,
                None,
                false,
                SourceKind::Process,
            ),
            mk(
                "opencode",
                AgentStatus::Working,
                None,
                None,
                true,
                SourceKind::Herdr,
            ),
        ];
        assert_eq!(select_primary_index(&agents), Some(2));
    }
}
