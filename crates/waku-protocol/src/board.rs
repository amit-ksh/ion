//! Goals and tasks: what the work is for, who owns each piece and where it
//! stands. One project and one agent are enough; goals and subtasks are optional.
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub const MAX_BOARD_TITLE: usize = 200;
pub const MAX_BOARD_DETAIL: usize = 16_000;
/// How deep subtasks may nest under one task.
pub const MAX_BOARD_DEPTH: usize = 4;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub id: Uuid,
    pub project_id: Uuid,
    pub title: String,
    pub detail: String,
    pub done: bool,
    pub created_at: u64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum BoardState {
    /// Written down. Nothing starts.
    #[default]
    Backlog,
    /// Its owner may start. An agent begins as soon as it is free.
    Ready,
    Working,
    /// Stopped, failed or out of budget; it needs a person.
    Blocked,
    /// The agent finished and a person has not accepted it yet.
    Review,
    Done,
    Canceled,
}
impl BoardState {
    pub const ALL: [Self; 7] = [
        Self::Backlog,
        Self::Ready,
        Self::Working,
        Self::Blocked,
        Self::Review,
        Self::Done,
        Self::Canceled,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Backlog => "Backlog",
            Self::Ready => "Ready",
            Self::Working => "Working",
            Self::Blocked => "Needs you",
            Self::Review => "Review",
            Self::Done => "Done",
            Self::Canceled => "Canceled",
        }
    }
    pub fn closed(self) -> bool {
        matches!(self, Self::Done | Self::Canceled)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoardTask {
    pub id: Uuid,
    /// Short number people can say, counted within the project.
    pub number: u32,
    pub project_id: Uuid,
    pub goal_id: Option<Uuid>,
    pub parent_id: Option<Uuid>,
    pub title: String,
    pub detail: String,
    pub state: BoardState,
    /// The saved agent that owns this; `None` is you.
    pub owner: Option<Uuid>,
    /// The conversation where the owner works on it.
    pub thread: Option<Uuid>,
    /// Why it needs a person, or the agent's closing words in review.
    pub note: Option<String>,
    pub revision: u64,
    pub created_at: u64,
    pub updated_at: u64,
}

/// What a person can change. The id is chosen by the client, so a repeated
/// request cannot create the same task twice.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoardTaskEdit {
    pub id: Uuid,
    pub project_id: Uuid,
    pub goal_id: Option<Uuid>,
    pub parent_id: Option<Uuid>,
    pub title: String,
    pub detail: String,
    pub owner: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum BudgetScope {
    Agent,
    Project,
}

/// Limits for one calendar month in the daemon's time zone. Plans have no
/// price per task, so these count what Ion can see.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkBudget {
    pub tokens: Option<u64>,
    pub minutes: Option<u64>,
    pub runs: Option<u64>,
}
impl WorkBudget {
    pub fn is_empty(&self) -> bool {
        self.tokens.is_none() && self.minutes.is_none() && self.runs.is_none()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkUsage {
    /// Tokens the harnesses reported.
    pub tokens: u64,
    /// Runs whose harness reported no tokens. Never counted as zero use.
    pub unknown_runs: u64,
    pub minutes: u64,
    pub runs: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkBudgetStatus {
    pub scope: BudgetScope,
    pub id: Uuid,
    pub budget: WorkBudget,
    pub usage: WorkUsage,
    /// A person chose to continue past the limit until the month ends.
    pub overridden: bool,
}
impl WorkBudgetStatus {
    /// The share of the tightest limit used so far, where 100 is all of it.
    pub fn percent(&self) -> Option<u64> {
        [
            (self.budget.tokens, self.usage.tokens),
            (self.budget.minutes, self.usage.minutes),
            (self.budget.runs, self.usage.runs),
        ]
        .into_iter()
        .filter_map(|(limit, used)| Some(used.saturating_mul(100) / limit?.max(1)))
        .max()
    }
    pub fn warns(&self) -> bool {
        self.percent().is_some_and(|percent| percent >= 80)
    }
    pub fn stops(&self) -> bool {
        !self.overridden && self.percent().is_some_and(|percent| percent >= 100)
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub goals: Vec<Goal>,
    pub tasks: Vec<BoardTask>,
    /// Agents that start nothing new until a person resumes them.
    pub paused_agents: Vec<Uuid>,
    pub budgets: Vec<WorkBudgetStatus>,
    /// The products an agency works on, with its crew and plan.
    #[serde(default)]
    pub agencies: Vec<crate::agency::Agency>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_warns_at_eighty_percent_and_stops_at_its_tightest_limit() {
        let mut status = WorkBudgetStatus {
            scope: BudgetScope::Agent,
            id: Uuid::new_v4(),
            budget: WorkBudget {
                tokens: Some(1_000),
                minutes: None,
                runs: Some(10),
            },
            usage: WorkUsage {
                tokens: 100,
                runs: 7,
                ..Default::default()
            },
            overridden: false,
        };
        assert_eq!(status.percent(), Some(70));
        assert!(!status.warns());
        status.usage.runs = 8;
        assert!(status.warns() && !status.stops());
        status.usage.tokens = 1_000;
        assert!(status.stops());
        status.overridden = true;
        assert!(status.warns() && !status.stops());
        status.budget = WorkBudget::default();
        assert_eq!(status.percent(), None);
        assert!(!status.stops());
    }
}
