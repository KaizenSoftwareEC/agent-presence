use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::detector::git::resolve_project_name;
use crate::domain::agent::{AgentStatus, DetectedAgent};
use crate::domain::catalog::AgentCatalog;

const CPU_WORKING_THRESHOLD: f32 = 2.0;

pub struct ProcessDetector {
    system: System,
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
        }
    }

    pub fn detect(&mut self, catalog: &AgentCatalog) -> Vec<DetectedAgent> {
        let refresh = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_cwd(UpdateKind::Always)
            .with_cpu();
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);

        let self_pid = std::process::id();
        let mut results = Vec::new();

        for (pid, process) in self.system.processes() {
            if process.thread_kind().is_some() {
                continue;
            }
            let pid_u32 = pid.as_u32();
            if pid_u32 == self_pid {
                continue;
            }

            let name = process.name().to_string_lossy();
            let cmdline: Vec<String> = process
                .cmd()
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();

            if is_electron_helper(&cmdline) {
                continue;
            }

            let Some(rule) = catalog.match_process(&name, &cmdline) else {
                continue;
            };

            let cwd_path = process.cwd();
            let cwd = cwd_path.map(|p| p.display().to_string());
            let project = cwd_path.and_then(resolve_project_name);
            let status = if process.cpu_usage() > CPU_WORKING_THRESHOLD {
                AgentStatus::Working
            } else {
                AgentStatus::Idle
            };

            results.push(DetectedAgent {
                id: rule.id.clone(),
                display_name: rule.display_name.clone(),
                asset_key: rule.asset_key.clone(),
                status,
                project,
                cwd,
                pid: pid_u32,
            });
        }

        results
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
}
