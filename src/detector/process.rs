use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::detector::git::{resolve_git_info, GitInfo};
use crate::domain::agent::{AgentStatus, DetectedAgent};
use crate::domain::catalog::{AgentCatalog, AgentRule};

const CPU_WORKING_THRESHOLD: f32 = 0.5;
const WORKING_GRACE_WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq)]
pub struct ProcInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub cmdline: Vec<String>,
    pub cpu_usage: f32,
    pub start_time: u64,
    pub cwd: Option<PathBuf>,
    pub is_thread: bool,
}

pub struct ProcessTrackerState {
    pub self_pid: u32,
    last_active: HashMap<(u32, u64), Instant>,
}

impl ProcessTrackerState {
    pub fn new(self_pid: u32) -> Self {
        Self {
            self_pid,
            last_active: HashMap::new(),
        }
    }
}

pub struct ProcessDetector {
    system: System,
    state: ProcessTrackerState,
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
            state: ProcessTrackerState::new(std::process::id()),
        }
    }

    pub fn detect(&mut self, catalog: &AgentCatalog) -> Vec<DetectedAgent> {
        let pass1 = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_cpu();
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, pass1);

        let mut procs: Vec<ProcInfo> = self
            .system
            .processes()
            .iter()
            .map(|(pid, process)| {
                let cmdline: Vec<String> = process
                    .cmd()
                    .iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect();
                ProcInfo {
                    pid: pid.as_u32(),
                    parent_pid: process.parent().map(|p| p.as_u32()),
                    name: process.name().to_string_lossy().into_owned(),
                    cmdline,
                    cpu_usage: process.cpu_usage(),
                    start_time: process.start_time(),
                    cwd: None,
                    is_thread: process.thread_kind().is_some(),
                }
            })
            .collect();

        let candidate_pids: Vec<Pid> = procs
            .iter()
            .filter(|p| candidate_rule(p, catalog, self.state.self_pid).is_some())
            .map(|p| Pid::from_u32(p.pid))
            .collect();
        if !candidate_pids.is_empty() {
            let pass2 = ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always);
            self.system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&candidate_pids),
                false,
                pass2,
            );
        }

        let cwd_by_pid: HashMap<u32, PathBuf> = candidate_pids
            .iter()
            .filter_map(|pid| {
                self.system
                    .process(*pid)
                    .and_then(|p| p.cwd())
                    .map(|cwd| (pid.as_u32(), cwd.to_path_buf()))
            })
            .collect();
        for p in &mut procs {
            p.cwd = cwd_by_pid.get(&p.pid).cloned();
        }

        analyze_processes(
            &procs,
            catalog,
            &mut self.state,
            Instant::now(),
            resolve_git_info,
        )
    }
}

fn candidate_rule<'a>(
    p: &ProcInfo,
    catalog: &'a AgentCatalog,
    self_pid: u32,
) -> Option<&'a AgentRule> {
    if p.is_thread || p.pid == self_pid || is_electron_helper(&p.cmdline) {
        return None;
    }
    catalog.match_process(&p.name, &p.cmdline)
}

pub fn analyze_processes<G>(
    procs: &[ProcInfo],
    catalog: &AgentCatalog,
    state: &mut ProcessTrackerState,
    now: Instant,
    git_info: G,
) -> Vec<DetectedAgent>
where
    G: Fn(&Path) -> GitInfo,
{
    let mut by_pid: HashMap<u32, &ProcInfo> = HashMap::with_capacity(procs.len());
    for p in procs.iter().filter(|p| !p.is_thread) {
        by_pid.insert(p.pid, p);
    }

    // Sum raw subtree CPU by propagating each process's CPU once up its ancestor chain.
    // Walking ancestors never sums the same process twice for a given root, and covers
    // chains deeper than 2 hops (agent -> sh -> cargo -> rustc).
    let mut subtree_cpu: HashMap<u32, f32> = HashMap::new();
    for p in procs.iter().filter(|p| !p.is_thread) {
        let mut visited = HashSet::new();
        let mut current = Some(p.pid);
        let mut steps = 0;
        while let Some(id) = current {
            if steps >= 64 || !visited.insert(id) {
                break;
            }
            *subtree_cpu.entry(id).or_insert(0.0) += p.cpu_usage;
            current = by_pid.get(&id).and_then(|info| info.parent_pid);
            steps += 1;
        }
    }

    let mut matched: Vec<(&ProcInfo, &AgentRule)> = Vec::new();
    for p in procs {
        if let Some(rule) = candidate_rule(p, catalog, state.self_pid) {
            matched.push((p, rule));
        }
    }
    matched.sort_by_key(|(p, _)| p.pid);

    let mut matched_rule_by_pid: HashMap<u32, &str> = HashMap::with_capacity(matched.len());
    for (p, rule) in &matched {
        matched_rule_by_pid.insert(p.pid, rule.id.as_str());
    }

    let mut roots: Vec<(&ProcInfo, &AgentRule)> = Vec::with_capacity(matched.len());
    for (p, rule) in matched {
        let mut has_matched_ancestor_same_rule = false;
        let mut visited = HashSet::new();
        let mut current = p.parent_pid;
        let mut steps = 0;
        while let Some(aid) = current {
            if steps >= 64 || !visited.insert(aid) {
                break;
            }
            if matched_rule_by_pid
                .get(&aid)
                .is_some_and(|id| *id == rule.id.as_str())
            {
                has_matched_ancestor_same_rule = true;
                break;
            }
            current = by_pid.get(&aid).and_then(|info| info.parent_pid);
            steps += 1;
        }
        if !has_matched_ancestor_same_rule {
            roots.push((p, rule));
        }
    }

    let active_keys: HashSet<(u32, u64)> =
        roots.iter().map(|(p, _)| (p.pid, p.start_time)).collect();
    state.last_active.retain(|key, _| active_keys.contains(key));

    let mut results = Vec::with_capacity(roots.len());
    for (p, rule) in roots {
        let total_cpu = subtree_cpu.get(&p.pid).copied().unwrap_or(0.0);
        let active_now = total_cpu > CPU_WORKING_THRESHOLD;
        let key = (p.pid, p.start_time);
        if active_now {
            state.last_active.insert(key, now);
        }

        let last_ts = state.last_active.get(&key).copied();
        let status = resolve_status(last_ts, now, WORKING_GRACE_WINDOW);
        let last_active_age_secs = last_ts.map(|ts| now.saturating_duration_since(ts).as_secs());
        let activity_score = if active_now {
            (total_cpu * 10.0).round() as u32
        } else {
            0
        };

        let git = p.cwd.as_deref().map(&git_info).unwrap_or_default();
        let cwd = p.cwd.as_ref().map(|path| path.display().to_string());

        results.push(DetectedAgent {
            id: rule.id.clone(),
            display_name: rule.display_name.clone(),
            asset_key: rule.asset_key.clone(),
            status,
            project: git.project,
            branch: git.branch,
            cwd,
            pid: p.pid,
            activity_score,
            last_active_age_secs,
            start_time: p.start_time,
        });
    }

    results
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

    use std::path::PathBuf;

    fn proc(
        pid: u32,
        parent: Option<u32>,
        name: &str,
        cmd: &[&str],
        cpu: f32,
        start_time: u64,
    ) -> ProcInfo {
        ProcInfo {
            pid,
            parent_pid: parent,
            name: name.to_string(),
            cmdline: cmd.iter().map(|s| s.to_string()).collect(),
            cpu_usage: cpu,
            start_time,
            cwd: Some(PathBuf::from("/tmp/project")),
            is_thread: false,
        }
    }

    fn git_for(_: &std::path::Path) -> crate::detector::git::GitInfo {
        crate::detector::git::GitInfo {
            project: Some("demo-repo".into()),
            branch: Some("main".into()),
        }
    }

    #[test]
    fn dedups_wrapper_and_child_same_agent_into_single_agent() {
        let c = AgentCatalog::builtin();
        let mut state = ProcessTrackerState::new(1);
        let procs = vec![
            proc(
                10,
                Some(5),
                "node",
                &["node", "/usr/local/bin/codex"],
                0.1,
                100,
            ),
            proc(11, Some(10), "codex", &["codex"], 0.2, 101),
            proc(12, Some(5), "codex", &["codex"], 0.0, 102),
            proc(5, Some(1), "bash", &["bash"], 0.0, 90),
        ];
        let out = analyze_processes(&procs, &c, &mut state, Instant::now(), git_for);
        assert_eq!(
            out.len(),
            2,
            "wrapper+child must collapse to one, independent root stays: {out:?}"
        );
        assert_eq!(out[0].pid, 10);
        assert_eq!(out[1].pid, 12);
        assert_eq!(out[0].id, "codex");
        assert_eq!(out[0].project.as_deref(), Some("demo-repo"));
    }

    #[test]
    fn subtree_cpu_covers_deep_chain_without_double_counting() {
        let c = AgentCatalog::builtin();
        let mut state = ProcessTrackerState::new(1);
        let procs = vec![
            proc(50, Some(1), "claude", &["claude"], 0.0, 100),
            proc(51, Some(50), "sh", &["sh"], 0.0, 101),
            proc(52, Some(51), "cargo", &["cargo"], 0.2, 102),
            proc(53, Some(52), "rustc", &["rustc"], 3.0, 103),
            proc(60, Some(1), "claude", &["claude"], 5.0, 104),
            proc(999, Some(1), "python3", &["python3", "other.py"], 50.0, 105),
        ];
        let out = analyze_processes(&procs, &c, &mut state, Instant::now(), git_for);
        assert_eq!(out.len(), 2);
        let a = out.iter().find(|a| a.pid == 50).unwrap();
        assert_eq!(a.status, AgentStatus::Working);
        assert_eq!(
            a.activity_score, 32,
            "expected (0+0+0.2+3.0)*10 rounded = 32, got {}",
            a.activity_score
        );
        let b = out.iter().find(|a| a.pid == 60).unwrap();
        assert_eq!(b.activity_score, 50);
    }

    #[test]
    fn pid_reuse_with_new_start_time_does_not_inherit_working_grace() {
        let c = AgentCatalog::builtin();
        let mut state = ProcessTrackerState::new(1);
        let t0 = Instant::now();
        let first = vec![proc(70, Some(1), "codex", &["codex"], 5.0, 1000)];
        assert_eq!(
            analyze_processes(&first, &c, &mut state, t0, git_for)[0].status,
            AgentStatus::Working
        );

        let t1 = t0 + Duration::from_secs(1);
        let reused = vec![proc(70, Some(1), "codex", &["codex"], 0.0, 2000)];
        let out = analyze_processes(&reused, &c, &mut state, t1, git_for);
        assert_eq!(
            out[0].status,
            AgentStatus::Idle,
            "reused PID inherited stale last_active"
        );
        assert_eq!(out[0].last_active_age_secs, None);
    }

    #[test]
    fn combines_small_cpu_below_threshold_and_filters_self_threads_and_helpers() {
        let c = AgentCatalog::builtin();
        let mut state = ProcessTrackerState::new(1);
        let mut self_proc = proc(1, None, "claude", &["claude"], 99.0, 10);
        self_proc.cwd = None;
        let mut thread = proc(81, Some(80), "claude", &["claude"], 50.0, 10);
        thread.is_thread = true;
        let helper = proc(
            82,
            Some(80),
            "claude",
            &["claude", "--type=renderer"],
            50.0,
            10,
        );
        let procs = vec![
            self_proc,
            thread,
            helper,
            proc(90, Some(1), "claude", &["claude"], 0.4, 20),
            proc(91, Some(90), "sh", &["sh"], 0.4, 21),
        ];
        let out = analyze_processes(&procs, &c, &mut state, Instant::now(), git_for);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].pid, 90);
        assert_eq!(
            out[0].status,
            AgentStatus::Working,
            "0.4 + 0.4 subtree CPU exceeds 0.5 threshold"
        );
    }
}
