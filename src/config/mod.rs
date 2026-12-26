use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use toml_edit::{value, DocumentMut};

use crate::fsutil;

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
    #[error("failed to parse config file at {path} for editing: {message}")]
    Edit { path: String, message: String },
    #[error("invalid Discord client ID '{0}': expected 17 to 20 digits")]
    InvalidClientId(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
            state_dir_base_from(dirs::state_dir(), dirs::data_local_dir(), dirs::cache_dir()),
        )
    }

    pub fn lock_file_path() -> PathBuf {
        Self::state_dir().join("daemon.lock")
    }

    pub(crate) fn legacy_pid_file_path() -> Option<PathBuf> {
        let legacy_base = resolve_dir(&["AGENT_PRESENCE_STATE_DIR"], dirs::cache_dir());
        let legacy_path = legacy_base.join("agent-presence.pid");
        if legacy_path == Self::pid_file_path() {
            None
        } else {
            Some(legacy_path)
        }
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

    pub fn status_file_path() -> PathBuf {
        Self::state_dir().join("status.json")
    }

    pub fn load() -> Result<Self, ConfigError> {
        Self::load_from(&Self::config_file_path())
    }

    pub fn safe_fallback() -> Self {
        Self {
            privacy_mode: true,
            show_branch: false,
            ..Self::default()
        }
    }

    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.display().to_string(),
                    source,
                });
            }
        };
        Self::parse_str(&raw, path)
    }

    fn parse_str(raw: &str, path: &Path) -> Result<Self, ConfigError> {
        let mut cfg: Self = toml::from_str(raw).map_err(|source| ConfigError::Parse {
            path: path.display().to_string(),
            source,
        })?;
        if cfg.poll_interval_secs == 0 {
            cfg.poll_interval_secs = 1;
        }
        Ok(cfg)
    }

    #[cfg(test)]
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        let body = toml::to_string_pretty(self)?;
        fsutil::write_atomic(path, body.as_bytes()).map_err(|source| ConfigError::Write {
            path: path.display().to_string(),
            source,
        })
    }

    pub fn write_privacy_mode(path: &Path, enabled: bool) -> Result<Self, ConfigError> {
        Self::edit_file(path, |doc| {
            set_value_preserving_decor(doc, "privacy_mode", value(enabled));
        })
    }

    pub fn write_client_id(path: &Path, id: &str) -> Result<Self, ConfigError> {
        let trimmed = validate_client_id(id)?;
        Self::edit_file(path, move |doc| {
            set_value_preserving_decor(doc, "client_id", value(trimmed.as_str()));
        })
    }

    fn edit_file(path: &Path, edit: impl FnOnce(&mut DocumentMut)) -> Result<Self, ConfigError> {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == ErrorKind::NotFound => String::new(),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.display().to_string(),
                    source,
                });
            }
        };
        let mut doc: DocumentMut =
            raw.parse()
                .map_err(|err: toml_edit::TomlError| ConfigError::Edit {
                    path: path.display().to_string(),
                    message: err.to_string(),
                })?;
        edit(&mut doc);
        let rendered = doc.to_string();
        let validated = Self::parse_str(&rendered, path)?;
        fsutil::write_atomic(path, rendered.as_bytes()).map_err(|source| ConfigError::Write {
            path: path.display().to_string(),
            source,
        })?;
        Ok(validated)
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

fn set_value_preserving_decor(doc: &mut DocumentMut, key: &str, mut next: toml_edit::Item) {
    if let (Some(existing), Some(next_val)) =
        (doc.get(key).and_then(|i| i.as_value()), next.as_value_mut())
    {
        *next_val.decor_mut() = existing.decor().clone();
    }
    doc[key] = next;
}

pub fn validate_client_id(raw: &str) -> Result<String, ConfigError> {
    let trimmed = raw.trim();
    let len = trimmed.len();
    if !(17..=20).contains(&len) || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ConfigError::InvalidClientId(trimmed.to_string()));
    }
    Ok(trimmed.to_string())
}

pub fn apply_config_reload(
    current: &mut Config,
    result: Result<Config, ConfigError>,
) -> Option<String> {
    match result {
        Ok(next) => {
            *current = next;
            None
        }
        Err(err) => Some(err.to_string()),
    }
}

pub fn initial_config_from(result: Result<Config, ConfigError>) -> (Config, Option<String>) {
    match result {
        Ok(cfg) => (cfg, None),
        Err(err) => {
            let message = err.to_string();
            (Config::safe_fallback(), Some(message))
        }
    }
}

pub(crate) fn state_dir_base_from(
    xdg_state: Option<PathBuf>,
    data_local: Option<PathBuf>,
    cache: Option<PathBuf>,
) -> Option<PathBuf> {
    xdg_state.or(data_local).or(cache)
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

    #[test]
    fn rejects_unknown_config_keys_and_names_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "privacy_mod = true\n").unwrap();
        let err = Config::load_from(&path).unwrap_err();
        assert!(
            err.to_string().contains("privacy_mod"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn safe_fallback_enables_privacy_and_hides_branch() {
        let cfg = Config::safe_fallback();
        assert!(cfg.privacy_mode);
        assert!(!cfg.show_branch);
    }

    #[test]
    fn reload_error_keeps_previous_config_and_clears_error_on_success() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut current = Config {
            privacy_mode: true,
            ..Config::default()
        };

        let bad_err = ConfigError::Parse {
            path: path.display().to_string(),
            source: toml::from_str::<Config>("privacy_mode = \"yes\"").unwrap_err(),
        };
        let reload_err = apply_config_reload(&mut current, Err(bad_err));
        assert!(reload_err.is_some());
        assert!(current.privacy_mode);
        assert_eq!(
            current,
            Config {
                privacy_mode: true,
                ..Config::default()
            }
        );

        let good = Config {
            privacy_mode: true,
            show_branch: false,
            poll_interval_secs: 4,
            ..Config::default()
        };
        let reload_err = apply_config_reload(&mut current, Ok(good.clone()));
        assert!(reload_err.is_none());
        assert_eq!(current, good);
    }

    #[test]
    fn cold_start_invalid_config_uses_safe_fallback_and_records_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "privacy_mode = \"not-a-bool\"\n").unwrap();

        let (cfg, err) = initial_config_from(Config::load_from(&path));
        assert!(cfg.privacy_mode);
        assert!(!cfg.show_branch);
        assert!(err.is_some());
    }

    #[test]
    fn missing_file_loads_defaults_and_poll_interval_zero_clamps_to_one() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.toml");
        assert_eq!(Config::load_from(&missing).unwrap(), Config::default());

        let path = dir.path().join("config.toml");
        std::fs::write(&path, "poll_interval_secs = 0\n").unwrap();
        assert_eq!(Config::load_from(&path).unwrap().poll_interval_secs, 1);
    }

    #[test]
    fn atomic_save_never_exposes_torn_or_default_configs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let cfg_a = Config {
            privacy_mode: true,
            poll_interval_secs: 7,
            hidden_projects: vec!["alpha-marker".into()],
            client_id: Some("1586128368909418600".into()),
            ..Config::default()
        };
        let cfg_b = Config {
            privacy_mode: false,
            poll_interval_secs: 11,
            hidden_projects: vec!["beta-marker".into()],
            client_id: Some("1586128368909418601".into()),
            ..Config::default()
        };
        cfg_a.save_to(&path).unwrap();

        let writer_path = path.clone();
        let writer_cfg_a = cfg_a.clone();
        let writer_cfg_b = cfg_b.clone();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer_stop = stop.clone();
        let writer = std::thread::spawn(move || {
            for i in 0..100 {
                let cfg = if i % 2 == 0 {
                    &writer_cfg_b
                } else {
                    &writer_cfg_a
                };
                cfg.save_to(&writer_path).unwrap();
            }
            writer_stop.store(true, std::sync::atomic::Ordering::SeqCst);
        });

        let mut reads = 0u32;
        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            let loaded =
                Config::load_from(&path).expect("reader must never fail to read atomic file");
            assert!(
                loaded == cfg_a || loaded == cfg_b,
                "torn config observed: {loaded:?}"
            );
            reads += 1;
        }
        writer.join().unwrap();
        assert!(reads > 0);
    }

    #[test]
    fn field_edits_preserve_comments_and_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "# my important comment\nprivacy_mode = false # inline note\nshow_branch = true\n",
        )
        .unwrap();

        let updated = Config::write_privacy_mode(&path, true).unwrap();
        assert!(updated.privacy_mode);
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("# my important comment"));
        assert!(raw.contains("# inline note"));

        let updated = Config::write_client_id(&path, "1586128368909418600").unwrap();
        assert_eq!(updated.client_id.as_deref(), Some("1586128368909418600"));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("# my important comment"));
        assert!(raw.contains("show_branch = true"));
    }

    #[test]
    fn validate_client_id_requires_17_to_20_ascii_digits() {
        assert_eq!(
            validate_client_id("  1586128368909418600  ").unwrap(),
            "1586128368909418600"
        );
        assert!(validate_client_id("abc").is_err());
        assert!(validate_client_id("1234567890").is_err());
        assert!(validate_client_id("123456789012345678901").is_err());
        assert!(validate_client_id("15861283689094186a0").is_err());
    }

    #[test]
    fn write_client_id_rejects_invalid_id_without_touching_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "privacy_mode = true\n").unwrap();
        assert!(Config::write_client_id(&path, "abc").is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "privacy_mode = true\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn saved_config_has_private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        Config::default().save_to(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "expected 0600, got {mode:o}");
    }
}
