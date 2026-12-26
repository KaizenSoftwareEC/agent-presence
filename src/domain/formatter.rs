use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::domain::agent::{DetectedAgent, PresenceSnapshot};

const PRIVATE_PROJECT_LABEL: &str = "a private project";
const MAX_DISCORD_TEXT_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscordActivity {
    pub details: String,
    pub state: String,
    pub large_image: String,
    pub large_text: String,
    pub small_image: Option<String>,
    pub small_text: Option<String>,
    pub start_timestamp: Option<u64>,
}

pub fn format_activity(
    snapshot: &PresenceSnapshot,
    config: &Config,
    session_start: u64,
) -> Option<DiscordActivity> {
    if snapshot.agents.is_empty() {
        return None;
    }

    let primary = snapshot.primary()?;

    if config.hide_when_idle && !snapshot.agents.iter().any(|a| a.status.is_active()) {
        return None;
    }

    let count = snapshot.agents.len();
    let details = if count == 1 {
        format!(
            "Using {} · {}",
            primary.display_name,
            primary.status.label()
        )
    } else {
        let names = distinct_agent_names(&snapshot.agents, primary);
        format!("{names} ({count} agents)")
    };

    let project_label = resolve_display_project(primary, config);
    let state = if count == 1 {
        match project_label {
            Some(project) => format!("in {project}"),
            None => primary.status.label().to_string(),
        }
    } else {
        let working = snapshot.working_count();

        let mut parts = Vec::new();
        if working > 0 {
            parts.push(format!("{working} working"));
        }
        if let Some(project) = project_label {
            parts.push(format!("in {project}"));
        }
        if parts.is_empty() {
            "Idle".to_string()
        } else {
            parts.join(" · ")
        }
    };

    let large_image = if primary.asset_key.is_empty() {
        "agent-presence".to_string()
    } else {
        primary.asset_key.clone()
    };

    let large_text = primary.display_name.clone();
    let small_image = Some(primary.status.asset_key().to_string());
    let small_text = Some(primary.status.label().to_string());

    Some(DiscordActivity {
        details: truncate_discord(&details),
        state: truncate_discord(&state),
        large_image,
        large_text: truncate_discord(&large_text),
        small_image,
        small_text: small_text.map(|s| truncate_discord(&s)),
        start_timestamp: config.show_elapsed.then_some(session_start),
    })
}

fn resolve_display_project(primary: &DetectedAgent, config: &Config) -> Option<String> {
    resolve_project_label(
        primary.project.as_deref(),
        primary.branch.as_deref(),
        config,
    )
}

pub(crate) fn resolve_project_label(
    project: Option<&str>,
    branch: Option<&str>,
    config: &Config,
) -> Option<String> {
    let raw = project.map(str::trim).filter(|s| !s.is_empty())?;

    if config.privacy_mode {
        return Some(PRIVATE_PROJECT_LABEL.to_string());
    }

    let is_hidden = config
        .hidden_projects
        .iter()
        .any(|hidden| hidden.trim().eq_ignore_ascii_case(raw));

    if is_hidden {
        return Some(PRIVATE_PROJECT_LABEL.to_string());
    }

    if config.show_branch {
        if let Some(branch) = branch.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(format!("{raw} ({branch})"));
        }
    }

    Some(raw.to_string())
}

fn distinct_agent_names(agents: &[DetectedAgent], primary: &DetectedAgent) -> String {
    let mut seen = HashSet::new();
    seen.insert(primary.id.as_str());

    let mut rest: Vec<(&str, &str)> = Vec::new();
    for agent in agents {
        if seen.insert(agent.id.as_str()) {
            rest.push((agent.id.as_str(), agent.display_name.as_str()));
        }
    }
    rest.sort_unstable_by(|a, b| a.0.cmp(b.0));

    let mut names = vec![primary.display_name.as_str()];
    if let Some((_, second)) = rest.first() {
        names.push(*second);
    }
    names.join(" + ")
}

fn truncate_discord(s: &str) -> String {
    if s.chars().count() <= MAX_DISCORD_TEXT_LEN {
        return s.to_string();
    }
    let mut out: String = s.chars().take(MAX_DISCORD_TEXT_LEN - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::agent::AgentStatus;

    fn sample_agent(
        id: &str,
        name: &str,
        status: AgentStatus,
        project: Option<&str>,
    ) -> DetectedAgent {
        DetectedAgent {
            id: id.into(),
            display_name: name.into(),
            asset_key: id.into(),
            status,
            project: project.map(Into::into),
            branch: None,
            cwd: None,
            pid: 100,
            activity_score: 0,
            last_active_age_secs: None,
            start_time: 0,
        }
    }

    #[test]
    fn formats_single_agent_activity() {
        let snapshot = PresenceSnapshot {
            agents: vec![sample_agent(
                "agy",
                "Antigravity",
                AgentStatus::Working,
                Some("agent-presence"),
            )],
            primary_index: Some(0),
            timestamp: 100,
        };
        let config = Config::default();

        let activity = format_activity(&snapshot, &config, 42).unwrap();
        assert_eq!(activity.details, "Using Antigravity · Working");
        assert_eq!(activity.state, "in agent-presence");
        assert_eq!(activity.large_image, "agy");
        assert_eq!(activity.large_text, "Antigravity");
        assert_eq!(activity.small_image.as_deref(), Some("status-working"));
        assert_eq!(activity.start_timestamp, Some(42));
    }

    #[test]
    fn formats_multi_agent_activity() {
        let snapshot = PresenceSnapshot {
            agents: vec![
                sample_agent(
                    "agy",
                    "Antigravity",
                    AgentStatus::Working,
                    Some("agent-presence"),
                ),
                sample_agent("opencode", "OpenCode", AgentStatus::Working, Some("api")),
                sample_agent("claude", "Claude Code", AgentStatus::Idle, Some("web")),
            ],
            primary_index: Some(0),
            timestamp: 100,
        };
        let config = Config::default();

        let activity = format_activity(&snapshot, &config, 42).unwrap();
        assert_eq!(activity.details, "Antigravity + Claude Code (3 agents)");
        assert_eq!(activity.state, "2 working · in agent-presence");
    }

    #[test]
    fn masks_project_in_privacy_mode_and_hidden_list() {
        let snapshot = PresenceSnapshot {
            agents: vec![sample_agent(
                "claude",
                "Claude Code",
                AgentStatus::Working,
                Some("SecretRepo"),
            )],
            primary_index: Some(0),
            timestamp: 100,
        };

        let privacy_cfg = Config {
            privacy_mode: true,
            ..Config::default()
        };
        assert_eq!(
            format_activity(&snapshot, &privacy_cfg, 1).unwrap().state,
            "in a private project"
        );

        let hidden_cfg = Config {
            hidden_projects: vec!["secretrepo".into()],
            ..Config::default()
        };
        assert_eq!(
            format_activity(&snapshot, &hidden_cfg, 1).unwrap().state,
            "in a private project"
        );
    }

    #[test]
    fn displays_branch_unless_disabled_or_private() {
        let mut agent = sample_agent(
            "agy",
            "Antigravity",
            AgentStatus::Working,
            Some("agent-presence"),
        );
        agent.branch = Some("main".into());
        let snapshot = PresenceSnapshot {
            agents: vec![agent],
            primary_index: Some(0),
            timestamp: 100,
        };

        assert_eq!(
            format_activity(&snapshot, &Config::default(), 1)
                .unwrap()
                .state,
            "in agent-presence (main)"
        );

        let no_branch_cfg = Config {
            show_branch: false,
            ..Config::default()
        };
        assert_eq!(
            format_activity(&snapshot, &no_branch_cfg, 1).unwrap().state,
            "in agent-presence"
        );

        let privacy_cfg = Config {
            privacy_mode: true,
            ..Config::default()
        };
        assert_eq!(
            format_activity(&snapshot, &privacy_cfg, 1).unwrap().state,
            "in a private project"
        );
    }

    #[test]
    fn returns_none_when_empty_or_hidden_when_idle() {
        let empty = PresenceSnapshot {
            agents: vec![],
            primary_index: None,
            timestamp: 0,
        };
        assert!(format_activity(&empty, &Config::default(), 1).is_none());

        let idle = PresenceSnapshot {
            agents: vec![sample_agent(
                "codex",
                "Codex CLI",
                AgentStatus::Idle,
                Some("app"),
            )],
            primary_index: Some(0),
            timestamp: 0,
        };
        let cfg = Config {
            hide_when_idle: true,
            ..Config::default()
        };
        assert!(format_activity(&idle, &cfg, 1).is_none());
    }

    #[test]
    fn multi_agent_names_are_stable_under_input_order_permutation() {
        let a1 = sample_agent("opencode", "OpenCode", AgentStatus::Working, Some("p1"));
        let a2 = sample_agent("claude", "Claude Code", AgentStatus::Working, Some("p2"));
        let a3 = sample_agent("codex", "Codex CLI", AgentStatus::Working, Some("p3"));
        let mut primary = sample_agent("agy", "Antigravity", AgentStatus::Working, Some("p0"));
        primary.pid = 1;

        let cfg = Config::default();
        let mut expected: Option<String> = None;
        let mut primary_holder;
        for perm in [
            vec![primary.clone(), a1.clone(), a2.clone(), a3.clone()],
            vec![a3.clone(), primary.clone(), a2.clone(), a1.clone()],
            vec![a2.clone(), a1.clone(), primary.clone(), a3.clone()],
            vec![a3.clone(), a2.clone(), a1.clone(), primary.clone()],
        ] {
            primary_holder = perm.iter().position(|a| a.id == primary.id).unwrap();
            let snapshot = PresenceSnapshot {
                agents: perm,
                primary_index: Some(primary_holder),
                timestamp: 1,
            };
            let details = format_activity(&snapshot, &cfg, 10).unwrap().details;
            if let Some(prev) = &expected {
                assert_eq!(&details, prev, "details changed with input order");
            } else {
                expected = Some(details);
            }
        }
    }
}
