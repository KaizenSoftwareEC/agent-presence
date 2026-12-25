use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Default public Discord Application ID bundled in official releases for zero-config usage.
///
/// Maintainers (KaizenSoftwareEC) can set their public Discord Application ID here before
/// tagging a release. Users may override it at any time via `AGENT_PRESENCE_CLIENT_ID`,
/// `DISCORD_CLIENT_ID`, or `client_id` in `config.toml`.
pub const DEFAULT_CLIENT_ID: &str = "1586128368909418600";

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file at {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse config file at {path}: {source}")]
    Parse {
        path: String,
        source: toml::de::Error,
    },
    #[error("failed to serialize config: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("failed to write config file at {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub client_id: Option<String>,
    pub poll_interval_secs: u64,
    pub privacy_mode: bool,
    pub hidden_projects: Vec<String>,
    pub show_branch: bool,
    pub show_elapsed: bool,
    pub hide_when_idle: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            client_id: None,
            poll_interval_secs: 5,
            privacy_mode: false,
            hidden_projects: Vec::new(),
            show_branch: true,
            show_elapsed: true,
            hide_when_idle: false,
        }
    }
}

impl Config {
    pub fn config_dir() -> PathBuf {
        resolve_dir(&["AGENT_PRESENCE_CONFIG_DIR"], dirs::config_dir())
    }

    pub fn state_dir() -> PathBuf {
        resolve_dir(
            &["AGENT_PRESENCE_STATE_DIR"],
            dirs::state_dir().or_else(dirs::cache_dir),
        )
    }

    pub fn config_file_path() -> PathBuf {
        Self::config_dir().join("config.toml")
    }

    pub fn agents_file_path() -> PathBuf {
        Self::config_dir().join("agents.toml")
    }

    pub fn pid_file_path() -> PathBuf {
        Self::state_dir().join("agent-presence.pid")
    }

    pub fn load() -> Result<Self, ConfigError> {
        Self::load_from(&Self::config_file_path())
    }

    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }

        let raw = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.display().to_string(),
            source,
        })?;
        let mut cfg: Self = toml::from_str(&raw).map_err(|source| ConfigError::Parse {
            path: path.display().to_string(),
            source,
        })?;
        if cfg.poll_interval_secs == 0 {
            cfg.poll_interval_secs = 1;
        }
        Ok(cfg)
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to(&Self::config_file_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
                path: parent.display().to_string(),
                source,
            })?;
        }
        let body = toml::to_string_pretty(self)?;
        std::fs::write(path, body).map_err(|source| ConfigError::Write {
            path: path.display().to_string(),
            source,
        })
    }

    pub fn effective_client_id(&self) -> Option<String> {
        self.effective_client_id_with_env(
            std::env::var("AGENT_PRESENCE_CLIENT_ID").ok(),
            std::env::var("DISCORD_CLIENT_ID").ok(),
        )
    }

    fn effective_client_id_with_env(
        &self,
        agent_env: Option<String>,
        discord_env: Option<String>,
    ) -> Option<String> {
        [
            agent_env,
            discord_env,
            self.client_id.clone(),
            (!DEFAULT_CLIENT_ID.is_empty()).then(|| DEFAULT_CLIENT_ID.to_string()),
        ]
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
    }
}

fn resolve_dir(env_keys: &[&str], fallback_base: Option<PathBuf>) -> PathBuf {
    for key in env_keys {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
    }

    fallback_base
        .unwrap_or_else(|| PathBuf::from("."))
        .join("agent-presence")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let cfg = Config::default();
        assert_eq!(cfg.poll_interval_secs, 5);
        assert!(!cfg.privacy_mode);
        assert!(cfg.show_branch);
        assert!(cfg.show_elapsed);
        assert!(!cfg.hide_when_idle);
        assert!(cfg.hidden_projects.is_empty());
    }

    #[test]
    fn round_trips_toml_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        let original = Config {
            client_id: Some("1234567890".into()),
            poll_interval_secs: 3,
            privacy_mode: true,
            hidden_projects: vec!["private-repo".into()],
            show_branch: false,
            show_elapsed: false,
            hide_when_idle: true,
        };

        original.save_to(&path).unwrap();
        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded, original);
    }

    #[test]
    fn client_id_precedence_respects_order() {
        let cfg = Config {
            client_id: Some("from-file".into()),
            ..Config::default()
        };
        assert_eq!(
            cfg.effective_client_id_with_env(
                Some("from-agent-env".into()),
                Some("from-discord-env".into())
            ),
            Some("from-agent-env".into())
        );
        assert_eq!(
            cfg.effective_client_id_with_env(Some("   ".into()), Some("from-discord-env".into())),
            Some("from-discord-env".into())
        );
        assert_eq!(
            cfg.effective_client_id_with_env(None, None),
            Some("from-file".into())
        );
        assert_eq!(
            Config::default().effective_client_id_with_env(None, None),
            Some(DEFAULT_CLIENT_ID.into())
        );
    }
}
