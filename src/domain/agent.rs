use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Working,
    Idle,
}

impl AgentStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::Idle => "Idle",
        }
    }

    pub fn asset_key(self) -> &'static str {
        match self {
            Self::Working => "status-working",
            Self::Idle => "status-idle",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Working)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedAgent {
    pub id: String,
    pub display_name: String,
    pub asset_key: String,
    pub status: AgentStatus,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub cwd: Option<String>,
    pub pid: u32,
    #[serde(skip)]
    pub activity_score: u32,
    #[serde(skip)]
    pub last_active_age_secs: Option<u64>,
    #[serde(skip)]
    pub start_time: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceSnapshot {
    pub agents: Vec<DetectedAgent>,
    pub primary_index: Option<usize>,
    pub timestamp: u64,
}

impl PresenceSnapshot {
    pub fn primary(&self) -> Option<&DetectedAgent> {
        self.primary_index.and_then(|idx| self.agents.get(idx))
    }

    pub fn working_count(&self) -> usize {
        self.agents
            .iter()
            .filter(|a| a.status == AgentStatus::Working)
            .count()
    }
}
