use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::detector::git::resolve_project_name;
use crate::domain::agent::{AgentStatus, DetectedAgent};
use crate::domain::catalog::AgentCatalog;

const CPU_WORKING_THRESHOLD: f32 = 0.5;
const WORKING_GRACE_WINDOW: Duration = Duration::from_secs(60);

pub struct ProcessDetector {
    system: System,
    last_active: HashMap<u32, Instant>,
}

impl Default for ProcessDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessDetector {
    pub fn new() -> Self {
        Self {
            system: System::new(),
            last_active: HashMap::new(),
        }
    }

    pub fn detect(&mut self, catalog: &AgentCatalog) -> Vec<DetectedAgent> {
        let now = Instant::now();

        // Pass 1: refresh CPU for all processes and only fetch cmdline for newly seen PIDs.
        // Avoids reading `/proc/<pid>/cwd` for hundreds of unrelated OS processes.
        let pass1 = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_cpu();
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, pass1);

        let self_pid = std::process::id();
        let mut parent_with_active_child: HashSet<u32> = HashSet::new();
        let mut matched_entries: Vec<(Pid, u32, String, String, String, f32)> = Vec::new();

        for (pid, process) in self.system.processes() {
            if process.thread_kind().is_some() {
                continue;
            }
            let pid_u32 = pid.as_u32();
            if pid_u32 == self_pid {
                continue;
            }

            let cmdline: Vec<String> = process
                .cmd()
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();

            if is_electron_helper(&cmdline) {
                continue;
            }

            // Track parents that currently have a non-thread, non-Electron-helper child running
            // (e.g. an AI agent executing cargo, npm, git, or pytest).
            if let Some(parent_pid) = process.parent() {
                parent_with_active_child.insert(parent_pid.as_u32());
            }

            let name = process.name().to_string_lossy();
            let Some(rule) = catalog.match_process(&name, &cmdline) else {
                continue;
            };

            matched_entries.push((
                *pid,
                pid_u32,
                rule.id.clone(),
                rule.display_name.clone(),
                rule.asset_key.clone(),
                process.cpu_usage(),
            ));
        }

        // Pass 2: refresh CWD only for the small set of matched agent processes.
        let matched_pids: Vec<Pid> = matched_entries.iter().map(|entry| entry.0).collect();
        let active_pid_set: HashSet<u32> = matched_entries.iter().map(|entry| entry.1).collect();
        if !matched_pids.is_empty() {
            let pass2 = ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always);
            self.system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&matched_pids),
                false,
                pass2,
            );
        }

        // Prune stale PID timestamps so memory stays bounded to live agents.
        self.last_active
            .retain(|pid, _| active_pid_set.contains(pid));

        let mut results = Vec::with_capacity(matched_entries.len());
        for (pid, pid_u32, id, display_name, asset_key, cpu_usage) in matched_entries {
            let has_child = parent_with_active_child.contains(&pid_u32);
            let active_now = cpu_usage > CPU_WORKING_THRESHOLD || has_child;

            if active_now {
                self.last_active.insert(pid_u32, now);
            }

            let status = resolve_status(
                self.last_active.get(&pid_u32).copied(),
                now,
                WORKING_GRACE_WINDOW,
            );

            let cwd_path = self.system.process(pid).and_then(|p| p.cwd());
            let cwd = cwd_path.map(|p| p.display().to_string());
            let project = cwd_path.and_then(resolve_project_name);

            results.push(DetectedAgent {
                id,
                display_name,
                asset_key,
                status,
                project,
                cwd,
                pid: pid_u32,
            });
        }

        results
    }
}

fn resolve_status(last_active: Option<Instant>, now: Instant, grace: Duration) -> AgentStatus {
    match last_active {
        Some(ts) if now.saturating_duration_since(ts) <= grace => AgentStatus::Working,
        _ => AgentStatus::Idle,
    }
}

fn is_electron_helper(cmdline: &[String]) -> bool {
    cmdline
        .iter()
        .any(|arg| arg.starts_with("--type=") || arg == "--crashpad-handler")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_electron_helper_processes() {
        assert!(is_electron_helper(&[
            "cursor".into(),
            "--type=renderer".into(),
            "--lang=en-US".into(),
        ]));
        assert!(is_electron_helper(&[
            "windsurf".into(),
            "--crashpad-handler".into(),
        ]));
        assert!(!is_electron_helper(&[
            "cursor".into(),
            "/home/user/project".into(),
        ]));
        assert!(!is_electron_helper(&[]));
    }

    #[test]
    fn status_respects_working_grace_window() {
        let now = Instant::now();
        let grace = Duration::from_secs(60);

        assert_eq!(resolve_status(None, now, grace), AgentStatus::Idle);
        assert_eq!(resolve_status(Some(now), now, grace), AgentStatus::Working);
        assert_eq!(
            resolve_status(Some(now - Duration::from_secs(45)), now, grace),
            AgentStatus::Working
        );
        assert_eq!(
            resolve_status(Some(now - Duration::from_secs(61)), now, grace),
            AgentStatus::Idle
        );
    }
}
