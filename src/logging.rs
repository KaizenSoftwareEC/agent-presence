use std::io;
use std::path::{Path, PathBuf};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::{layer::SubscriberExt, EnvFilter};

use crate::config::Config;
use crate::fsutil;

pub fn init_cli_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .try_init();
}

pub fn default_logs_dir() -> PathBuf {
    if let Ok(val) = std::env::var("AGENT_PRESENCE_LOGS_DIR") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    logs_dir_for(std::env::consts::OS, dirs::home_dir(), Config::state_dir())
}

pub(crate) fn logs_dir_for(os: &str, home: Option<PathBuf>, state_dir: PathBuf) -> PathBuf {
    if os == "macos" {
        if let Some(h) = home {
            return h.join("Library/Logs/agent-presence");
        }
    }
    state_dir.join("logs")
}

fn build_daemon_subscriber(
    log_dir: &Path,
) -> io::Result<(
    impl tracing::Subscriber + Send + Sync + 'static,
    WorkerGuard,
)> {
    fsutil::create_private_dir_all(log_dir)?;
    let appender = Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("agent-presence")
        .filename_suffix("log")
        .max_log_files(7)
        .build(log_dir)
        .map_err(|err| io::Error::other(err.to_string()))?;
    let (writer, guard) = tracing_appender::non_blocking(appender);

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_target(true)
                .with_writer(writer),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(false)
                .with_writer(std::io::stderr),
        );
    Ok((subscriber, guard))
}

pub fn init_daemon_tracing(log_dir: &Path) -> io::Result<WorkerGuard> {
    let (subscriber, guard) = build_daemon_subscriber(log_dir)?;
    let _ = tracing::subscriber::set_global_default(subscriber);
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn logs_dir_defaults_per_os_and_env_override() {
        let state = PathBuf::from("/state");
        assert_eq!(
            logs_dir_for("macos", Some(PathBuf::from("/Users/alice")), state.clone()),
            PathBuf::from("/Users/alice/Library/Logs/agent-presence")
        );
        assert_eq!(
            logs_dir_for("linux", Some(PathBuf::from("/home/alice")), state.clone()),
            PathBuf::from("/state/logs")
        );
        assert_eq!(
            logs_dir_for("windows", Some(PathBuf::from("C:/Users/a")), state.clone()),
            PathBuf::from("/state/logs")
        );
    }

    #[test]
    fn daemon_file_logs_are_written_without_ansi_codes() {
        let dir = tempfile::tempdir().unwrap();
        let (subscriber, guard) = build_daemon_subscriber(dir.path()).unwrap();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(agent = "claude", "daemon log line marker");
        });
        drop(guard);

        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(entries.len(), 1, "expected one log file, got {entries:?}");
        let content = std::fs::read_to_string(&entries[0]).unwrap();
        assert!(
            content.contains("daemon log line marker"),
            "log file missing line: {content}"
        );
        assert!(content.contains("claude"));
        assert!(
            !content.contains('\u{1b}'),
            "log file contains ANSI escapes: {content}"
        );
    }
}
