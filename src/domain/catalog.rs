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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub package_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_cmdline_tokens: Vec<String>,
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
                process_names: vec!["agy".into(), "antigravity-cli".into()],
                cmdline_tokens: vec!["agy".into(), "antigravity".into(), "antigravity-cli".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "claude".into(),
                display_name: "Claude Code".into(),
                asset_key: "claude".into(),
                process_names: vec!["claude".into()],
                cmdline_tokens: vec!["claude".into(), "claude-code".into()],
                package_dirs: vec!["@anthropic-ai/claude-code/".into()],
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "opencode".into(),
                display_name: "OpenCode".into(),
                asset_key: "opencode".into(),
                process_names: vec!["opencode".into()],
                cmdline_tokens: vec!["opencode".into(), "opencode-ai".into()],
                package_dirs: vec!["opencode-ai/".into()],
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "codex".into(),
                display_name: "Codex CLI".into(),
                asset_key: "codex".into(),
                process_names: vec!["codex".into()],
                cmdline_tokens: vec!["codex".into()],
                package_dirs: vec!["@openai/codex/".into()],
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "pi".into(),
                display_name: "Pi Agent".into(),
                asset_key: "pi".into(),
                process_names: vec!["pi".into()],
                cmdline_tokens: vec!["pi".into(), "pi-coding-agent".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "kimi".into(),
                display_name: "Kimi CLI".into(),
                asset_key: "kimi".into(),
                process_names: vec!["kimi".into()],
                cmdline_tokens: vec!["kimi".into(), "kimi-cli".into()],
                package_dirs: vec!["kimi-cli/".into()],
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "gemini".into(),
                display_name: "Gemini CLI".into(),
                asset_key: "gemini".into(),
                process_names: vec!["gemini".into()],
                cmdline_tokens: vec!["gemini".into(), "gemini-cli".into()],
                package_dirs: vec!["@google/gemini-cli/".into()],
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "aider".into(),
                display_name: "Aider".into(),
                asset_key: "aider".into(),
                process_names: vec!["aider".into()],
                cmdline_tokens: vec!["aider".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "goose".into(),
                display_name: "Goose".into(),
                asset_key: "goose".into(),
                process_names: vec!["goose".into()],
                cmdline_tokens: vec!["goose".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: vec![
                    "-dir".into(),
                    "--dir".into(),
                    "--table".into(),
                    "postgres".into(),
                    "mysql".into(),
                    "sqlite3".into(),
                    "up-by-one".into(),
                    "down-by-one".into(),
                    "up-to".into(),
                    "down-to".into(),
                ],
            },
            AgentRule {
                id: "amp".into(),
                display_name: "Amp".into(),
                asset_key: "amp".into(),
                process_names: vec!["amp".into()],
                cmdline_tokens: vec!["amp".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "grok".into(),
                display_name: "Grok CLI".into(),
                asset_key: "grok".into(),
                process_names: vec!["grok".into()],
                cmdline_tokens: vec!["grok".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "qwen".into(),
                display_name: "Qwen Code".into(),
                asset_key: "qwen".into(),
                process_names: vec!["qwen".into()],
                cmdline_tokens: vec!["qwen".into(), "qwen-code".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "cursor-agent".into(),
                display_name: "Cursor".into(),
                asset_key: "cursor-agent".into(),
                process_names: vec!["cursor-agent".into()],
                cmdline_tokens: vec!["cursor-agent".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: Vec::new(),
            },
            AgentRule {
                id: "cline".into(),
                display_name: "Cline".into(),
                asset_key: "cline".into(),
                process_names: vec!["cline".into()],
                cmdline_tokens: vec!["cline".into()],
                package_dirs: Vec::new(),
                exclude_cmdline_tokens: Vec::new(),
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

        for rule in &self.rules {
            let name_match = rule
                .process_names
                .iter()
                .any(|candidate| normalize_token(candidate) == normalized_name);
            if name_match && !is_excluded_by_tokens(rule, cmdline) {
                return Some(rule);
            }
        }

        if !is_runtime_wrapper(&normalized_name) {
            return None;
        }

        let target = select_wrapper_target(&normalized_name, cmdline)?;
        self.rules
            .iter()
            .find(|rule| wrapper_target_matches(rule, target))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WrapperTarget<'a> {
    Script(&'a str),
    Module(&'a str),
}

fn is_excluded_by_tokens(rule: &AgentRule, cmdline: &[String]) -> bool {
    if rule.exclude_cmdline_tokens.is_empty() {
        return false;
    }
    cmdline.iter().skip(1).take(4).any(|arg| {
        rule.exclude_cmdline_tokens
            .iter()
            .any(|ex| ex.trim().eq_ignore_ascii_case(arg.trim()))
    })
}

fn is_runtime_wrapper(normalized_name: &str) -> bool {
    matches!(
        normalized_name,
        "node"
            | "nodejs"
            | "bun"
            | "deno"
            | "python"
            | "python3"
            | "sh"
            | "bash"
            | "zsh"
            | "cmd"
            | "powershell"
            | "pwsh"
    ) || is_versioned_python(normalized_name)
}

fn is_versioned_python(name: &str) -> bool {
    name.strip_prefix("python3.")
        .is_some_and(|minor| !minor.is_empty() && minor.bytes().all(|b| b.is_ascii_digit()))
}

fn is_shell_runtime(name: &str) -> bool {
    matches!(name, "sh" | "bash" | "zsh")
}

fn is_powershell_runtime(name: &str) -> bool {
    matches!(name, "powershell" | "pwsh")
}

fn select_wrapper_target<'a>(runtime: &str, cmdline: &'a [String]) -> Option<WrapperTarget<'a>> {
    let mut i = 1;
    while i < cmdline.len() {
        let token = cmdline[i].trim();
        if token.is_empty() {
            return None;
        }
        let low = token.to_ascii_lowercase();

        if runtime == "cmd" && token.starts_with('/') {
            match low.as_str() {
                "/c" | "/k" => {
                    let next = cmdline.get(i + 1)?.as_str();
                    return if is_script_candidate(next) {
                        Some(WrapperTarget::Script(next))
                    } else {
                        None
                    };
                }
                "/d" | "/q" | "/s" | "/u" | "/a" => {
                    i += 1;
                    continue;
                }
                _ if low.starts_with("/v:") => {
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }

        if token.starts_with('-') {
            if low.contains('=') {
                i += 1;
                continue;
            }
            if is_powershell_runtime(runtime) {
                if low == "-file" || low == "-f" {
                    let next = cmdline.get(i + 1)?.as_str();
                    return if is_script_candidate(next) {
                        Some(WrapperTarget::Script(next))
                    } else {
                        None
                    };
                }
                if low == "-command" || low == "-c" {
                    return None;
                }
                if matches!(
                    low.as_str(),
                    "-executionpolicy" | "-windowstyle" | "-inputformat" | "-outputformat"
                ) {
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }

            if runtime == "python" || runtime.starts_with("python3") {
                if low == "-c" {
                    return None;
                }
                if low == "-m" {
                    let module = cmdline.get(i + 1)?.trim();
                    return if module.is_empty() {
                        None
                    } else {
                        Some(WrapperTarget::Module(module))
                    };
                }
                if matches!(low.as_str(), "-w" | "-x") {
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }

            if is_shell_runtime(runtime) {
                if low == "-c" || (!low.starts_with("--") && low.ends_with('c')) {
                    return None;
                }
                if low == "-o" {
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }

            // Node / Bun / Deno runtimes.
            if matches!(low.as_str(), "-e" | "--eval" | "-p" | "--print") {
                return None;
            }
            if matches!(
                low.as_str(),
                "-r" | "--require" | "--import" | "--loader" | "--experimental-loader"
            ) {
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }

        // First positional token after the interpreter is its script entrypoint;
        // later positional tokens are arguments passed TO that script.
        return if is_script_candidate(token) {
            Some(WrapperTarget::Script(token))
        } else {
            None
        };
    }

    None
}

fn is_script_candidate(arg: &str) -> bool {
    let trimmed = arg.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    trimmed.contains('/')
        || trimmed.contains('\\')
        || [
            ".js", ".mjs", ".cjs", ".ts", ".py", ".ps1", ".sh", ".cmd", ".bat", ".exe",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn wrapper_target_matches(rule: &AgentRule, target: WrapperTarget<'_>) -> bool {
    let token_match = |value: &str| {
        rule.cmdline_tokens
            .iter()
            .any(|t| normalize_token(t) == value)
    };

    match target {
        WrapperTarget::Module(module) => {
            let m = module.trim().to_ascii_lowercase();
            !m.is_empty()
                && (token_match(&m)
                    || rule
                        .cmdline_tokens
                        .iter()
                        .any(|t| t.eq_ignore_ascii_case(module.trim())))
        }
        WrapperTarget::Script(path) => {
            let normalized_path = path.replace('\\', "/").to_ascii_lowercase();
            let package_match = rule.package_dirs.iter().any(|frag| {
                let f = frag.trim().replace('\\', "/").to_ascii_lowercase();
                !f.is_empty() && normalized_path.contains(&f)
            });
            if package_match {
                return true;
            }
            if let Some(stem) = extract_executable_stem(path) {
                if token_match(&stem) {
                    return true;
                }
            }

            let parts: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
            if parts.len() >= 2 {
                let parent = normalize_token(parts[parts.len() - 2]);
                if token_match(&parent) {
                    return true;
                }
                if matches!(parent.as_str(), "bin" | "dist") && parts.len() >= 3 {
                    let grandparent = normalize_token(parts[parts.len() - 3]);
                    if token_match(&grandparent) {
                        return true;
                    }
                }
            }
            false
        }
    }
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

    let last_segment = trimmed.rsplit(['/', '\\']).next()?;
    let lower = last_segment.to_ascii_lowercase();

    let stem = lower
        .strip_suffix(".exe")
        .or_else(|| lower.strip_suffix(".cmd"))
        .or_else(|| lower.strip_suffix(".bat"))
        .or_else(|| lower.strip_suffix(".mjs"))
        .or_else(|| lower.strip_suffix(".cjs"))
        .or_else(|| lower.strip_suffix(".js"))
        .or_else(|| lower.strip_suffix(".ts"))
        .or_else(|| lower.strip_suffix(".py"))
        .or_else(|| lower.strip_suffix(".ps1"))
        .or_else(|| lower.strip_suffix(".sh"))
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

    fn ids_of(catalog: &AgentCatalog, name: &str, args: &[&str]) -> Option<String> {
        let cmd: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        catalog.match_process(name, &cmd).map(|r| r.id.clone())
    }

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
            catalog
                .match_process("cursor-agent", &[])
                .map(|r| r.id.as_str()),
            Some("cursor-agent")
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
        assert_eq!(
            catalog.match_process("node", &cmd).map(|r| r.id.as_str()),
            Some("claude")
        );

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

    #[test]
    fn flag_values_and_post_script_args_never_match() {
        let c = AgentCatalog::builtin();
        assert_eq!(
            ids_of(&c, "node", &["node", "app.js", "--model", "codex"]),
            None
        );
        assert_eq!(
            ids_of(&c, "python", &["python", "train.py", "--config", "gemini"]),
            None
        );
        assert_eq!(
            ids_of(&c, "python", &["python", "train.py", "kimi.py"]),
            None
        );
        assert_eq!(
            ids_of(&c, "node", &["node", "server.js", "--agent", "pi"]),
            None
        );
        assert_eq!(
            ids_of(&c, "bash", &["bash", "-c", "claude --print hi"]),
            None
        );
        assert_eq!(
            ids_of(&c, "sh", &["sh", "-lc", "exec claude --print"]),
            None
        );
        assert_eq!(
            ids_of(&c, "node", &["node", "-e", "require('/x/codex.js')"]),
            None
        );
        assert_eq!(
            ids_of(&c, "powershell", &["powershell", "-Command", "claude"]),
            None
        );
    }

    #[test]
    fn matches_claude_npm_cli_js_in_package_path_but_not_loose_cli_js() {
        let c = AgentCatalog::builtin();
        assert_eq!(
            ids_of(
                &c,
                "node",
                &[
                    "node",
                    "/usr/local/lib/node_modules/@anthropic-ai/claude-code/cli.js"
                ]
            ),
            Some("claude".to_string())
        );
        assert_eq!(
            ids_of(
                &c,
                "node",
                &[
                    "node",
                    r"C:\Users\a\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\cli.js"
                ]
            ),
            Some("claude".to_string())
        );
        assert_eq!(
            ids_of(&c, "node", &["node", "/some/unrelated/dir/cli.js"]),
            None
        );
        assert_eq!(ids_of(&c, "node", &["node", "cli.js"]), None);
    }

    #[test]
    fn versioned_python_and_powershell_wrappers_match_agents() {
        let c = AgentCatalog::builtin();
        assert_eq!(
            ids_of(&c, "python3.12", &["python3.12", "/opt/venv/bin/aider"]),
            Some("aider".into())
        );
        assert_eq!(
            ids_of(&c, "python3.13", &["python3.13", "/opt/venv/bin/kimi"]),
            Some("kimi".into())
        );
        assert_eq!(
            ids_of(
                &c,
                "python3.12.exe",
                &["python3.12.exe", r"C:\tools\kimi.exe"]
            ),
            Some("kimi".into())
        );
        assert_eq!(
            ids_of(
                &c,
                "pwsh",
                &[
                    "pwsh",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                    r"C:\tools\claude.ps1"
                ]
            ),
            Some("claude".into())
        );
        assert_eq!(
            ids_of(
                &c,
                "powershell.exe",
                &["powershell.exe", "-File", "claude.ps1"]
            ),
            Some("claude".into())
        );
    }

    #[test]
    fn ide_main_processes_do_not_false_positive_but_clis_do() {
        let c = AgentCatalog::builtin();
        assert_eq!(
            ids_of(&c, "cursor-agent", &["cursor-agent"]),
            Some("cursor-agent".into())
        );
        assert_eq!(ids_of(&c, "cursor", &["cursor"]), None);
        assert_eq!(ids_of(&c, "Cursor.exe", &["Cursor.exe"]), None);
        assert_eq!(ids_of(&c, "windsurf", &["windsurf"]), None);
        assert_eq!(ids_of(&c, "Windsurf.exe", &["Windsurf.exe"]), None);
        assert_eq!(ids_of(&c, "antigravity", &["antigravity"]), None);
        assert_eq!(ids_of(&c, "agy", &["agy"]), Some("agy".into()));
        assert_eq!(
            ids_of(&c, "antigravity-cli", &["antigravity-cli"]),
            Some("agy".into())
        );
        assert_eq!(
            ids_of(&c, "node", &["node", "/usr/local/bin/antigravity"]),
            Some("agy".into())
        );
    }

    #[test]
    fn goose_migration_binary_is_excluded_via_tokens() {
        let c = AgentCatalog::builtin();
        assert_eq!(ids_of(&c, "goose", &["goose"]), Some("goose".into()));
        assert_eq!(
            ids_of(
                &c,
                "goose",
                &["goose", "postgres", "postgresql://localhost/db", "up"]
            ),
            None
        );
        assert_eq!(
            ids_of(&c, "goose", &["goose", "-dir", "migrations", "up"]),
            None
        );
    }

    #[test]
    fn custom_package_dirs_and_exclude_tokens_from_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agents.toml");
        let raw = r#"
[[agents]]
id = "custombot"
display_name = "Custom Bot"
asset_key = "custombot"
process_names = []
cmdline_tokens = ["special-token"]
package_dirs = ["@acme/custombot/"]
exclude_cmdline_tokens = ["--migrations"]

[[agents]]
id = "goose"
display_name = "Goose"
asset_key = "goose"
process_names = ["goose"]
cmdline_tokens = ["goose"]
exclude_cmdline_tokens = ["--goose-migrate"]
"#;
        std::fs::write(&path, raw).unwrap();
        let c = AgentCatalog::load_with_overrides(&path).unwrap();
        assert_eq!(
            ids_of(&c, "node", &["node", "/npm/@acme/custombot/src/entry.js"]),
            Some("custombot".into())
        );
        assert_eq!(
            ids_of(&c, "node", &["node", "/npm/other/src/entry.js"]),
            None
        );
        assert_eq!(
            ids_of(&c, "goose", &["goose", "--goose-migrate", "up"]),
            None
        );
    }
}
