use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::detector::git::resolve_project_name;
use crate::domain::agent::{AgentStatus, DetectedAgent, SourceKind};
use crate::domain::catalog::AgentCatalog;

const HERDR_CMD_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Default)]
pub struct HerdrDetector {
    bin_path: Option<String>,
}

impl HerdrDetector {
    pub fn new() -> Self {
        let bin_path = std::env::var("HERDR_BIN_PATH")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self { bin_path }
    }

    pub fn detect(&self, catalog: &AgentCatalog) -> Option<Vec<DetectedAgent>> {
        let bin = self.bin_path.as_deref().unwrap_or("herdr");
        let agents_json = run_herdr_command(bin, &["agent", "list"])?;
        let workspaces_json = run_herdr_command(bin, &["workspace", "list"]);

        parse_herdr_output(&agents_json, workspaces_json.as_deref(), catalog)
    }
}

#[derive(Debug, Deserialize)]
struct HerdrAgentListResponse {
    result: HerdrAgentListResult,
}

#[derive(Debug, Deserialize)]
struct HerdrAgentListResult {
    #[serde(default)]
    agents: Vec<HerdrAgentEntry>,
}

#[derive(Debug, Deserialize)]
struct HerdrAgentEntry {
    agent: String,
    #[serde(default)]
    agent_status: String,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    foreground_cwd: Option<String>,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    workspace_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HerdrWorkspaceListResponse {
    result: HerdrWorkspaceListResult,
}

#[derive(Debug, Deserialize)]
struct HerdrWorkspaceListResult {
    #[serde(default)]
    workspaces: Vec<HerdrWorkspaceEntry>,
}

#[derive(Debug, Deserialize)]
struct HerdrWorkspaceEntry {
    workspace_id: String,
    #[serde(default)]
    label: Option<String>,
}

pub fn parse_herdr_output(
    agents_json: &str,
    workspaces_json: Option<&str>,
    catalog: &AgentCatalog,
) -> Option<Vec<DetectedAgent>> {
    let parsed_agents: HerdrAgentListResponse = serde_json::from_str(agents_json).ok()?;

    let workspace_labels: HashMap<String, String> = workspaces_json
        .and_then(|raw| serde_json::from_str::<HerdrWorkspaceListResponse>(raw).ok())
        .map(|resp| {
            resp.result
                .workspaces
                .into_iter()
                .filter_map(|ws| {
                    let label = ws.label?.trim().to_string();
                    if label.is_empty() {
                        None
                    } else {
                        Some((ws.workspace_id, label))
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let agents = parsed_agents
        .result
        .agents
        .into_iter()
        .map(|entry| {
            let rule = catalog.find_by_id(&entry.agent);
            let id = rule
                .map(|r| r.id.clone())
                .unwrap_or_else(|| entry.agent.trim().to_ascii_lowercase());
            let display_name = rule
                .map(|r| r.display_name.clone())
                .unwrap_or_else(|| capitalize(&entry.agent));
            let asset_key = rule
                .map(|r| r.asset_key.clone())
                .unwrap_or_else(|| id.clone());

            let workspace = entry
                .workspace_id
                .as_ref()
                .and_then(|ws_id| workspace_labels.get(ws_id).cloned());

            let cwd = entry
                .foreground_cwd
                .filter(|s| !s.trim().is_empty())
                .or_else(|| entry.cwd.filter(|s| !s.trim().is_empty()));

            let project = cwd
                .as_deref()
                .and_then(|c| resolve_project_name(Path::new(c)))
                .or_else(|| workspace.clone())
                .or(entry.name.filter(|n| !n.trim().is_empty()));

            DetectedAgent {
                id,
                display_name,
                asset_key,
                status: AgentStatus::from_herdr_str(&entry.agent_status),
                project,
                cwd,
                workspace,
                focused: entry.focused,
                source: SourceKind::Herdr,
                pid: None,
            }
        })
        .collect();

    Some(agents)
}

fn run_herdr_command(bin: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + HERDR_CMD_TIMEOUT;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let output = child.wait_with_output().ok()?;
                return String::from_utf8(output.stdout).ok();
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn capitalize(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_herdr_095_json_fixtures() {
        let agents_json = r#"{
            "id": "cli:agent:list",
            "result": {
                "agents": [
                    {
                        "agent": "agy",
                        "agent_session": {"agent": "agy", "kind": "id", "source": "herdr:antigravity_cli", "value": "f946b64c"},
                        "agent_status": "idle",
                        "cwd": "/home/hitsu/repositorios/kaizen-software/kaizen-software-page",
                        "focused": false,
                        "foreground_cwd": "/home/hitsu/repositorios/kaizen-software/kaizen-software-page",
                        "pane_id": "w7X:p1",
                        "workspace_id": "w7X"
                    },
                    {
                        "agent": "agy",
                        "agent_status": "working",
                        "cwd": "/home/hitsu/repositorios",
                        "focused": true,
                        "foreground_cwd": "/home/hitsu/repositorios",
                        "pane_id": "w7Z:p1",
                        "workspace_id": "w7Z"
                    }
                ],
                "type": "agent_list"
            }
        }"#;

        let workspaces_json = r#"{
            "id": "cli:workspace:list",
            "result": {
                "type": "workspace_list",
                "workspaces": [
                    {"workspace_id": "w7X", "label": "kaizen-software-page", "focused": false, "agent_status": "idle"},
                    {"workspace_id": "w7Z", "label": "repositorios", "focused": true, "agent_status": "working"}
                ]
            }
        }"#;

        let catalog = AgentCatalog::builtin();
        let parsed = parse_herdr_output(agents_json, Some(workspaces_json), &catalog).unwrap();
        assert_eq!(parsed.len(), 2);

        assert_eq!(parsed[0].id, "agy");
        assert_eq!(parsed[0].display_name, "Antigravity");
        assert_eq!(parsed[0].status, AgentStatus::Idle);
        assert_eq!(parsed[0].workspace.as_deref(), Some("kaizen-software-page"));
        assert!(!parsed[0].focused);
        assert_eq!(parsed[0].source, SourceKind::Herdr);

        assert_eq!(parsed[1].status, AgentStatus::Working);
        assert!(parsed[1].focused);
        assert_eq!(parsed[1].workspace.as_deref(), Some("repositorios"));
    }

    #[test]
    fn returns_none_on_invalid_json() {
        let catalog = AgentCatalog::builtin();
        assert!(parse_herdr_output("not json", None, &catalog).is_none());
    }
}
