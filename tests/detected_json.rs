use agent_presence::domain::agent::{AgentStatus, DetectedAgent};

#[test]
fn detected_agent_json_exposes_activity_timing_fields() {
    let agent = DetectedAgent {
        id: "claude".into(),
        display_name: "Claude Code".into(),
        asset_key: "claude".into(),
        status: AgentStatus::Working,
        project: Some("repo".into()),
        branch: Some("main".into()),
        cwd: Some("/tmp/repo".into()),
        pid: 77,
        activity_score: 42,
        last_active_age_secs: Some(3),
        start_time: 1_700_000_000,
    };
    let value = serde_json::to_value(&agent).unwrap();
    assert_eq!(value["start_time"], 1_700_000_000);
    assert_eq!(value["activity_score"], 42);
    assert_eq!(value["last_active_age_secs"], 3);
}
