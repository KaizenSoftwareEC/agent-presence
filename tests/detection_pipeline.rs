use std::path::{Path, PathBuf};
use std::time::Instant;

use agent_presence::config::Config;
use agent_presence::detector::git::GitInfo;
use agent_presence::detector::process::{analyze_processes, ProcInfo, ProcessTrackerState};
use agent_presence::detector::{select_primary_index, select_primary_sticky};
use agent_presence::domain::agent::{AgentStatus, DetectedAgent};
use agent_presence::domain::catalog::AgentCatalog;
use agent_presence::domain::formatter::format_activity;
use agent_presence::domain::session::SessionTimer;

fn proc(pid: u32, parent: Option<u32>, name: &str, cmd: &[&str], cwd: &str) -> ProcInfo {
    ProcInfo {
        pid,
        parent_pid: parent,
        name: name.to_string(),
        cmdline: cmd.iter().map(|s| s.to_string()).collect(),
        cpu_usage: 1.0,
        start_time: 1_000 + u64::from(pid),
        cwd: Some(PathBuf::from(cwd)),
        is_thread: false,
    }
}

fn fake_git(cwd: &Path) -> GitInfo {
    GitInfo {
        project: cwd.file_name().map(|n| n.to_string_lossy().into_owned()),
        branch: Some("main".into()),
    }
}

fn agent(pid: u32, status: AgentStatus, score: u32, start: u64) -> DetectedAgent {
    DetectedAgent {
        id: "claude".into(),
        display_name: "Claude Code".into(),
        asset_key: "claude".into(),
        status,
        project: None,
        branch: None,
        cwd: None,
        pid,
        activity_score: score,
        last_active_age_secs: None,
        start_time: start,
    }
}

#[test]
fn sticky_primary_and_deterministic_tie_break() {
    let agents = vec![
        agent(20, AgentStatus::Working, 90, 100),
        agent(10, AgentStatus::Working, 5, 90),
    ];
    assert_eq!(select_primary_index(&agents), Some(0));
    assert_eq!(select_primary_sticky(&agents, Some(10)), Some(1));
    assert_eq!(select_primary_sticky(&agents, Some(10)), Some(1));
    assert_eq!(select_primary_sticky(&agents, None), Some(0));

    // Full tie broken deterministically toward lowest PID regardless of input order.
    let tied_a = vec![
        agent(50, AgentStatus::Idle, 0, 500),
        agent(30, AgentStatus::Idle, 0, 500),
    ];
    let tied_b = vec![
        agent(30, AgentStatus::Idle, 0, 500),
        agent(50, AgentStatus::Idle, 0, 500),
    ];
    let pa = select_primary_index(&tied_a).unwrap();
    let pb = select_primary_index(&tied_b).unwrap();
    assert_eq!(tied_a[pa].pid, 30);
    assert_eq!(tied_b[pb].pid, 30);
}

#[test]
fn session_timer_uses_primary_process_start_and_resets_on_change() {
    let mut timer = SessionTimer::default();
    let a = agent(10, AgentStatus::Working, 10, 1_700_000_000);
    let b = agent(20, AgentStatus::Working, 10, 1_700_000_500);

    assert_eq!(timer.start_for(Some(&a), 1_700_010_000), 1_700_000_000);
    assert_eq!(timer.start_for(Some(&a), 1_700_010_500), 1_700_000_000);
    assert_eq!(timer.start_for(Some(&b), 1_700_011_000), 1_700_000_500);
    assert_eq!(timer.start_for(None, 1_700_012_000), 1_700_012_000);
    assert_eq!(timer.start_for(Some(&a), 1_700_020_000), 1_700_000_000);
}

#[test]
fn mixed_processes_dedup_and_privacy_hold_end_to_end() {
    let catalog = AgentCatalog::builtin();
    let mut state = ProcessTrackerState::new(1);
    let procs = vec![
        proc(
            1,
            Some(9),
            "Cursor.exe",
            &["Cursor.exe"],
            "/work/editor-ide",
        ),
        proc(
            100,
            Some(9),
            "node",
            &[
                "node",
                "/usr/lib/node_modules/@anthropic-ai/claude-code/cli.js",
            ],
            "/clients/acme-secret",
        ),
        proc(
            101,
            Some(100),
            "claude",
            &["claude"],
            "/clients/acme-secret",
        ),
        proc(200, Some(9), "codex", &["codex"], "/work/codex-one"),
        proc(300, Some(9), "codex", &["codex"], "/work/codex-two"),
        proc(
            400,
            Some(9),
            "goose",
            &["goose", "-dir", "migrations", "up"],
            "/work/db",
        ),
    ];
    let snapshot_agents = analyze_processes(&procs, &catalog, &mut state, Instant::now(), fake_git);
    assert_eq!(
        snapshot_agents.len(),
        3,
        "expected 1 claude (deduped wrapper+child) + 2 codex, got {snapshot_agents:?}"
    );
    assert!(snapshot_agents.iter().any(|a| a.pid == 100));
    assert!(!snapshot_agents.iter().any(|a| a.pid == 101));
    assert_eq!(
        snapshot_agents.iter().filter(|a| a.id == "codex").count(),
        2
    );
    assert!(!snapshot_agents
        .iter()
        .any(|a| a.id == "cursor-agent" || a.id == "goose"));

    let mut primary = 0usize;
    for (i, a) in snapshot_agents.iter().enumerate() {
        if a.id == "claude" {
            primary = i;
        }
    }
    let snapshot = agent_presence::domain::agent::PresenceSnapshot {
        agents: snapshot_agents,
        primary_index: Some(primary),
        timestamp: 1_700_000_000,
    };
    let cfg = Config {
        privacy_mode: true,
        ..Config::default()
    };
    let act = format_activity(&snapshot, &cfg, 1_700_000_000).unwrap();
    assert_eq!(act.state, "3 working · in a private project");
    assert!(!format!("{act:?}").contains("acme-secret"));
    assert!(!format!("{act:?}").contains("codex-one"));
    assert!(!format!("{act:?}").contains("main"));
}
