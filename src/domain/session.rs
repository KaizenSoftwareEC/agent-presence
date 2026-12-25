use crate::domain::agent::DetectedAgent;

/// Tracks elapsed-presence start time for the current primary agent session.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SessionTimer {
    primary_key: Option<(u32, u64)>,
    session_start: u64,
}

impl SessionTimer {
    /// Returns a stable elapsed-timer start for the given primary agent.
    /// Uses the primary process `start_time` (epoch seconds) and only changes when
    /// the primary `(pid, start_time)` changes or after all agents disappear.
    pub fn start_for(&mut self, primary: Option<&DetectedAgent>, fallback_now: u64) -> u64 {
        match primary {
            None => {
                self.primary_key = None;
                fallback_now
            }
            Some(agent) => {
                let key = (agent.pid, agent.start_time);
                if self.primary_key != Some(key) {
                    self.primary_key = Some(key);
                    self.session_start = if agent.start_time > 0 {
                        agent.start_time
                    } else {
                        fallback_now
                    };
                }
                self.session_start
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::agent::AgentStatus;

    fn agent(pid: u32, start_time: u64) -> DetectedAgent {
        DetectedAgent {
            id: "claude".into(),
            display_name: "Claude Code".into(),
            asset_key: "claude".into(),
            status: AgentStatus::Working,
            project: None,
            branch: None,
            cwd: None,
            pid,
            activity_score: 0,
            last_active_age_secs: None,
            start_time,
        }
    }

    #[test]
    fn zero_start_time_falls_back_to_now_and_same_key_is_stable() {
        let mut timer = SessionTimer::default();
        let a = agent(5, 0);
        assert_eq!(timer.start_for(Some(&a), 500), 500);
        assert_eq!(timer.start_for(Some(&a), 999), 500);
    }
}
