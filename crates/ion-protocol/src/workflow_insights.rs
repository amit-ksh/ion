//! How a workflow has been doing, worked out from the runs Ion kept.
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

/// The newest runs one summary looks at.
pub const INSIGHT_RUNS: u16 = 50;
/// Fewer runs than this say too little to change anything.
pub const INSIGHT_MINIMUM: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowInsights {
    pub workflow_id: Uuid,
    /// The runs these numbers are about.
    pub runs: u32,
    /// They are only the runs since the steps or their agents last changed.
    /// False while there are too few of those, so older runs are included.
    pub since_change: bool,
    pub completed: u32,
    pub stopped: u32,
    /// Working, or waiting for the user.
    pub open: u32,
    /// Seconds from start to finish of a typical finished run.
    pub seconds: Option<u64>,
    /// The part of it in which no step was working: Ion was waiting for you.
    pub waiting_seconds: Option<u64>,
    /// Tokens of a typical finished run. Missing when an agent does not report.
    pub tokens: Option<u64>,
    pub steps: Vec<StepInsights>,
    /// Runs without a failed step, before and since the last change.
    pub before: Option<FirstTry>,
    pub now: Option<FirstTry>,
    pub suggestion: Option<WorkflowSuggestion>,
}

/// How many runs got through without any step failing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FirstTry {
    pub clean: u32,
    pub runs: u32,
}

/// One step of the workflow as it is now, across the runs that reached it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StepInsights {
    pub title: String,
    pub runs: u32,
    /// Times it finished, counting every round of a loop.
    pub attempts: u32,
    /// Attempts that did not pass.
    pub failed: u32,
    /// Runs in which its very first attempt did not pass.
    pub failed_first: u32,
    /// What it takes in one typical run, all rounds together.
    pub seconds: Option<u64>,
    pub tokens: Option<u64>,
    /// The command that failed most often, as typed.
    pub failing_command: Option<String>,
}

/// One change worth trying, with the numbers behind it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSuggestion {
    pub reason: String,
    pub advice: String,
    /// Position of the step to change.
    pub step: u16,
    /// That step's instructions with the change made. Nothing is saved until
    /// the user saves the workflow. Missing when only the user can decide.
    pub instructions: Option<String>,
}
