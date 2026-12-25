use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("failed to read custom agents catalog at {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse custom agents catalog at {path}: {source}")]
    Parse {
        path: String,
        source: toml::de::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRule {
    pub id: String,
    pub display_name: String,
    pub asset_key: String,
    #[serde(default)]
    pub process_names: Vec<String>,
    #[serde(default)]
    pub cmdline_tokens: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CustomCatalogFile {
    #[serde(default)]
    agents: Vec<AgentRule>,
}

#[derive(Debug, Clone)]
pub struct AgentCatalog {
    rules: Vec<AgentRule>,
}

impl Default for AgentCatalog {
    fn default() -> Self {
        Self::builtin()
    }
}

impl AgentCatalog {
    pub fn builtin() -> Self {
        let rules = vec![
            AgentRule {
                id: "agy".into(),
                display_name: "Antigravity".into(),
                asset_key: "agy".into(),
                process_names: vec!["agy".into(), "antigravity".into(), "antigravity-cli".into()],
                cmdline_tokens: vec!["agy".into(), "antigravity".into(), "antigravity-cli".into()],
            },
            AgentRule {
                id: "claude".into(),
                display_name: "Claude Code".into(),
                asset_key: "claude".into(),
                process_names: vec!["claude".into()],
                cmdline_tokens: vec!["claude".into(), "claude-code".into()],
            },
            AgentRule {
                id: "opencode".into(),
                display_name: "OpenCode".into(),
                asset_key: "opencode".into(),
                process_names: vec!["opencode".into()],
                cmdline_tokens: vec!["opencode".into()],
            },
            AgentRule {
                id: "codex".into(),
                display_name: "Codex CLI".into(),
                asset_key: "codex".into(),
                process_names: vec!["codex".into()],
                cmdline_tokens: vec!["codex".into()],
            },
            AgentRule {
                id: "pi".into(),
                display_name: "Pi Agent".into(),
                asset_key: "pi".into(),
                process_names: vec!["pi".into()],
                cmdline_tokens: vec!["pi".into(), "pi-coding-agent".into()],
            },
            AgentRule {
                id: "kimi".into(),
                display_name: "Kimi CLI".into(),
                asset_key: "kimi".into(),
                process_names: vec!["kimi".into()],
                cmdline_tokens: vec!["kimi".into(), "kimi-cli".into()],
            },
            AgentRule {
                id: "gemini".into(),
                display_name: "Gemini CLI".into(),
                asset_key: "gemini".into(),
                process_names: vec!["gemini".into()],
                cmdline_tokens: vec!["gemini".into(), "gemini-cli".into()],
            },
            AgentRule {
                id: "aider".into(),
                display_name: "Aider".into(),
                asset_key: "aider".into(),
                process_names: vec!["aider".into()],
                cmdline_tokens: vec!["aider".into()],
            },
            AgentRule {
                id: "goose".into(),
                display_name: "Goose".into(),
                asset_key: "goose".into(),
                process_names: vec!["goose".into()],
                cmdline_tokens: vec!["goose".into()],
            },
            AgentRule {
                id: "amp".into(),
                display_name: "Amp".into(),
                asset_key: "amp".into(),
                process_names: vec!["amp".into()],
                cmdline_tokens: vec!["amp".into()],
            },
            AgentRule {
                id: "grok".into(),
                display_name: "Grok CLI".into(),
                asset_key: "grok".into(),
                process_names: vec!["grok".into()],
                cmdline_tokens: vec!["grok".into()],
            },
            AgentRule {
                id: "qwen".into(),
                display_name: "Qwen Code".into(),
                asset_key: "qwen".into(),
                process_names: vec!["qwen".into()],
                cmdline_tokens: vec!["qwen".into(), "qwen-code".into()],
            },
            AgentRule {
                id: "cursor-agent".into(),
                display_name: "Cursor".into(),
                asset_key: "cursor-agent".into(),
                process_names: vec!["cursor-agent".into(), "cursor".into()],
                cmdline_tokens: vec!["cursor-agent".into(), "cursor".into()],
            },
            AgentRule {
                id: "windsurf".into(),
                display_name: "Windsurf".into(),
                asset_key: "windsurf".into(),
                process_names: vec!["windsurf".into()],
                cmdline_tokens: vec!["windsurf".into()],
            },
            AgentRule {
                id: "cline".into(),
                display_name: "Cline".into(),
                asset_key: "cline".into(),
                process_names: vec!["cline".into()],
                cmdline_tokens: vec!["cline".into()],
            },
        ];

        Self { rules }
    }

    pub fn load_with_overrides(path: &Path) -> Result<Self, CatalogError> {
        let mut catalog = Self::builtin();
        if !path.exists() {
            return Ok(catalog);
        }

        let raw = std::fs::read_to_string(path).map_err(|source| CatalogError::Read {
            path: path.display().to_string(),
            source,
        })?;
        let parsed: CustomCatalogFile =
            toml::from_str(&raw).map_err(|source| CatalogError::Parse {
                path: path.display().to_string(),
                source,
            })?;

        catalog.merge(parsed.agents);
        Ok(catalog)
    }

    pub fn merge(&mut self, custom_rules: Vec<AgentRule>) {
        let mut index_by_id: HashMap<String, usize> = self
            .rules
            .iter()
            .enumerate()
            .map(|(idx, rule)| (rule.id.to_ascii_lowercase(), idx))
            .collect();

        for rule in custom_rules {
            let key = rule.id.to_ascii_lowercase();
            if let Some(&existing_idx) = index_by_id.get(&key) {
                self.rules[existing_idx] = rule;
            } else {
                index_by_id.insert(key, self.rules.len());
                self.rules.push(rule);
            }
        }
    }

    pub fn match_process(&self, process_name: &str, cmdline: &[String]) -> Option<&AgentRule> {
        let normalized_name = normalize_token(process_name);

        // First pass: exact process binary stem match.
        if let Some(rule) = self.rules.iter().find(|rule| {
            rule.process_names
                .iter()
                .any(|candidate| normalize_token(candidate) == normalized_name)
        }) {
            return Some(rule);
        }

        // Second pass: wrapper runtimes (node, bun, python, etc.) inspecting exact argv tokens
        // or executable filename stems.
        if !is_runtime_wrapper(&normalized_name) {
            return None;
        }

        // Skip argv[0] (the runtime binary itself) when inspecting wrapper invocations.
        let args = cmdline.get(1..).unwrap_or(&[]);
        for arg in args {
            // Stop scanning after an explicit prompt/flag terminator would be unsafe for some CLIs,
            // so we only accept standalone tokens or path stems matching a known agent.
            if let Some(stem) = extract_executable_stem(arg) {
                if let Some(rule) = self.rules.iter().find(|rule| {
                    rule.cmdline_tokens
                        .iter()
                        .any(|token| normalize_token(token) == stem)
                }) {
                    return Some(rule);
                }
            }
        }

        None
    }
}

fn is_runtime_wrapper(normalized_name: &str) -> bool {
    matches!(
        normalized_name,
        "node" | "nodejs" | "bun" | "deno" | "python" | "python3" | "sh" | "bash" | "zsh" | "cmd"
    )
}

fn normalize_token(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let stripped = lower
        .strip_suffix(".exe")
        .or_else(|| lower.strip_suffix(".cmd"))
        .or_else(|| lower.strip_suffix(".bat"))
        .or_else(|| lower.strip_suffix(".ps1"))
        .unwrap_or(&lower);
    stripped.to_string()
}

fn extract_executable_stem(arg: &str) -> Option<String> {
    let trimmed = arg.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }

    // Extract the last path segment across both POSIX and Windows separators.
    let last_segment = trimmed.rsplit(['/', '\\']).next()?;
    let lower = last_segment.to_ascii_lowercase();

    // Strip common script/binary extensions only when matching an exact candidate.
    let stem = lower
        .strip_suffix(".exe")
        .or_else(|| lower.strip_suffix(".cmd"))
        .or_else(|| lower.strip_suffix(".bat"))
        .or_else(|| lower.strip_suffix(".mjs"))
        .or_else(|| lower.strip_suffix(".cjs"))
        .or_else(|| lower.strip_suffix(".js"))
        .or_else(|| lower.strip_suffix(".ts"))
        .or_else(|| lower.strip_suffix(".py"))
        .unwrap_or(&lower);

    if stem.is_empty() {
        None
    } else {
        Some(stem.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_direct_binary_names_and_windows_exe() {
        let catalog = AgentCatalog::builtin();
        assert_eq!(
            catalog.match_process("claude", &[]).map(|r| r.id.as_str()),
            Some("claude")
        );
        assert_eq!(
            catalog
                .match_process("opencode.exe", &[])
                .map(|r| r.id.as_str()),
            Some("opencode")
        );
        assert_eq!(
            catalog.match_process("agy", &[]).map(|r| r.id.as_str()),
            Some("agy")
        );
        assert_eq!(
            catalog.match_process("pi", &[]).map(|r| r.id.as_str()),
            Some("pi")
        );
        assert_eq!(
            catalog
                .match_process("kimi.exe", &[])
                .map(|r| r.id.as_str()),
            Some("kimi")
        );
        assert_eq!(
            catalog.match_process("cursor", &[]).map(|r| r.id.as_str()),
            Some("cursor-agent")
        );
        assert_eq!(
            catalog
                .match_process("Cursor.exe", &[])
                .map(|r| r.id.as_str()),
            Some("cursor-agent")
        );
        assert_eq!(
            catalog
                .match_process("windsurf", &[])
                .map(|r| r.id.as_str()),
            Some("windsurf")
        );
        assert_eq!(
            catalog
                .match_process("Windsurf.exe", &[])
                .map(|r| r.id.as_str()),
            Some("windsurf")
        );
    }

    #[test]
    fn short_pi_name_does_not_false_positive() {
        let catalog = AgentCatalog::builtin();
        for name in ["pip", "pip3", "ping", "pipewire", "picom", "pidof", "api"] {
            assert!(
                catalog.match_process(name, &[name.into()]).is_none(),
                "expected no match for process {name}"
            );
        }
        assert!(catalog
            .match_process("python3", &["python3".into(), "-m".into(), "pip".into()])
            .is_none());
        assert!(catalog
            .match_process(
                "node",
                &["node".into(), "/home/user/my-api/index.js".into()]
            )
            .is_none());
    }

    #[test]
    fn matches_node_and_python_wrapped_agents() {
        let catalog = AgentCatalog::builtin();
        let cmd = vec![
            "node".into(),
            "/usr/local/lib/node_modules/@anthropic-ai/claude-code/cli.js".into(),
        ];
        // "cli.js" is not the token; test direct agent entry script name.
        assert!(catalog.match_process("node", &cmd).is_none());

        let codex_cmd = vec![
            "node".into(),
            "/usr/local/bin/codex".into(),
            "--model".into(),
            "o3".into(),
        ];
        assert_eq!(
            catalog
                .match_process("node", &codex_cmd)
                .map(|r| r.id.as_str()),
            Some("codex")
        );

        let aider_cmd = vec!["python3".into(), "/opt/venv/bin/aider".into()];
        assert_eq!(
            catalog
                .match_process("python3", &aider_cmd)
                .map(|r| r.id.as_str()),
            Some("aider")
        );
    }

    #[test]
    fn loads_and_merges_custom_agents_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.toml");
        std::fs::write(
            &path,
            r#"
[[agents]]
id = "custombot"
display_name = "Custom Bot"
asset_key = "custombot"
process_names = ["custombot"]
cmdline_tokens = ["custombot"]

[[agents]]
id = "agy"
display_name = "Google Antigravity"
asset_key = "agy-custom"
process_names = ["agy"]
cmdline_tokens = ["agy"]
"#,
        )
        .unwrap();

        let catalog = AgentCatalog::load_with_overrides(&path).unwrap();
        assert_eq!(
            catalog
                .match_process("custombot", &[])
                .map(|r| r.display_name.as_str()),
            Some("Custom Bot")
        );
        assert_eq!(
            catalog
                .match_process("agy", &[])
                .map(|r| r.display_name.as_str()),
            Some("Google Antigravity")
        );
    }
}
