use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Working,
    Idle,
    Blocked,
    Done,
    Unknown,
}

impl AgentStatus {
    pub fn from_herdr_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "working" | "running" | "busy" => Self::Working,
            "idle" | "ready" => Self::Idle,
            "blocked" | "waiting" | "waiting_for_input" | "needs_input" => Self::Blocked,
            "done" | "completed" => Self::Done,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::Idle => "Idle",
            Self::Blocked => "Waiting for input",
            Self::Done => "Done",
            Self::Unknown => "Active",
        }
    }

    pub fn asset_key(self) -> &'static str {
        match self {
            Self::Working => "status-working",
            Self::Idle => "status-idle",
            Self::Blocked => "status-blocked",
            Self::Done => "status-done",
            Self::Unknown => "status-idle",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Working | Self::Blocked)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Herdr,
    Process,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedAgent {
    pub id: String,
    pub display_name: String,
    pub asset_key: String,
    pub status: AgentStatus,
    pub project: Option<String>,
    pub cwd: Option<String>,
    pub workspace: Option<String>,
    pub focused: bool,
    pub source: SourceKind,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceSnapshot {
    pub agents: Vec<DetectedAgent>,
    pub primary_index: Option<usize>,
    pub herdr_active: bool,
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
