//! An agency: the crew that takes one product from an idea to launch and looks
//! after it from then on. It is made of ordinary parts, saved agents and board
//! tasks, so everything it does can be opened, changed or done by hand. This
//! module describes the crew, the stages and who hands what to whom; the
//! engine lives in the daemon.
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::board::{BoardState, BoardTask};
use crate::workflow_files::Grant;

/// A project's own crew and plan, in place of the ones that ship with Ion.
pub const AGENCY_FILE: &str = ".ion/agency.json";
pub const MAX_AGENCY_FILE: u64 = 256 * 1024;
/// Where the crew writes what the next one needs to know.
pub const NOTES_FOLDER: &str = "agency";
pub const MAX_IDEA: usize = 8_000;
/// How often a lead may send the same work back before a person decides.
pub const MAX_ROUNDS: u8 = 2;
/// Tasks one plan may add.
pub const MAX_PLANNED: usize = 12;
const MAX_ROLES: usize = 24;
const MAX_TASKS: usize = 80;
const DAY: u64 = 24 * 60 * 60;

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, TS,
)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    #[default]
    Idea,
    Design,
    Build,
    Check,
    Launch,
    Grow,
    /// Has no end: whatever repeats goes on here.
    Care,
}
impl Stage {
    pub const ALL: [Self; 7] = [
        Self::Idea,
        Self::Design,
        Self::Build,
        Self::Check,
        Self::Launch,
        Self::Grow,
        Self::Care,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Idea => "Idea",
            Self::Design => "Design",
            Self::Build => "Build",
            Self::Check => "Check",
            Self::Launch => "Launch",
            Self::Grow => "Grow",
            Self::Care => "Care",
        }
    }
    /// What is true once the stage is over.
    pub fn outcome(self) -> &'static str {
        match self {
            Self::Idea => "We know what to make, for whom and in which order",
            Self::Design => "It has a name, a look and screens to build from",
            Self::Build => "The first version runs",
            Self::Check => "It works for a stranger and is safe to open up",
            Self::Launch => "It is online and people have been told",
            Self::Grow => "The right people keep hearing about it",
            Self::Care => "It stays up, safe and better every week",
        }
    }
    pub fn next(self) -> Option<Self> {
        Self::ALL.get(self as usize + 1).copied()
    }
}

/// How much thinking a role needs. It decides the model a new agent starts
/// with; people change it like any other agent's.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Strength {
    /// Decides or reviews; a mistake costs everyone after it.
    Strong,
    #[default]
    Balanced,
    /// Short, frequent work.
    Fast,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RolePlan {
    /// Short and unique, such as `engineer`. Tasks name it.
    pub role: String,
    pub name: String,
    /// The role this one answers to, which also reviews its work.
    #[serde(default)]
    pub reports_to: Option<String>,
    pub expertise: String,
    pub instructions: String,
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub strength: Strength,
    #[serde(default)]
    pub may: Vec<Grant>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskPlan {
    /// Short and unique; `after` names it.
    pub key: String,
    pub stage: Stage,
    pub role: String,
    pub title: String,
    pub detail: String,
    /// Tasks that have to be done first.
    #[serde(default)]
    pub after: Vec<String>,
    /// Public, paid or hard to undo: it starts only when a person says so.
    #[serde(default)]
    pub careful: bool,
    /// Its answer lists the tasks of this stage. They replace the stage's own.
    #[serde(default)]
    pub plans: Option<Stage>,
    /// Comes back this many days after it was done.
    #[serde(default)]
    pub every_days: Option<u16>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Blueprint {
    pub roles: Vec<RolePlan>,
    pub tasks: Vec<TaskPlan>,
}
impl Blueprint {
    pub fn shipped() -> Self {
        Self::parse(include_str!("agency/blueprint.json")).expect("the shipped agency is valid")
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let plan: Self = serde_json::from_str(text)
            .map_err(|error| format!("This is not an agency file: {error}"))?;
        plan.check()?;
        Ok(plan)
    }
    /// Every name leads somewhere, nobody reports in a circle, and no task
    /// waits for one that comes later.
    fn check(&self) -> Result<(), String> {
        if self.roles.is_empty() || self.roles.len() > MAX_ROLES {
            return Err(format!("An agency has 1 to {MAX_ROLES} roles"));
        }
        if self.tasks.is_empty() || self.tasks.len() > MAX_TASKS {
            return Err(format!("An agency has 1 to {MAX_TASKS} tasks"));
        }
        for (index, role) in self.roles.iter().enumerate() {
            if self.roles[..index]
                .iter()
                .any(|other| other.role == role.role)
            {
                return Err(format!("There are two roles called “{}”", role.role));
            }
            // Leads come first, which also rules out circles.
            if let Some(lead) = &role.reports_to
                && !self.roles[..index].iter().any(|other| other.role == *lead)
            {
                return Err(format!(
                    "“{}” reports to “{lead}”, which has to be listed before it",
                    role.role
                ));
            }
        }
        for (index, task) in self.tasks.iter().enumerate() {
            let earlier = &self.tasks[..index];
            if earlier.iter().any(|other| other.key == task.key) {
                return Err(format!("There are two tasks called “{}”", task.key));
            }
            if !self.roles.iter().any(|role| role.role == task.role) {
                return Err(format!("“{}” needs a role “{}”", task.key, task.role));
            }
            for after in &task.after {
                let known = earlier
                    .iter()
                    .any(|other| other.key == *after && other.stage <= task.stage);
                if !known {
                    return Err(format!(
                        "“{}” waits for “{after}”, which has to be listed before it",
                        task.key
                    ));
                }
            }
        }
        Ok(())
    }
}

/// When a person has to say yes. Careful tasks ask in every case.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Autonomy {
    /// Accept every result yourself.
    EveryTask,
    /// Leads accept results; you open each new stage.
    #[default]
    EveryStage,
    /// Only what is public, paid or hard to undo.
    OnlyCareful,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CrewMember {
    pub role: String,
    pub agent_id: Uuid,
    pub reports_to: Option<Uuid>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgencyTask {
    pub task_id: Uuid,
    pub stage: Stage,
    pub after: Vec<Uuid>,
    pub careful: bool,
    pub plans: Option<Stage>,
    pub every_days: Option<u16>,
    /// Times its lead has sent it back since a person last looked.
    #[serde(default)]
    pub rounds: u8,
    /// The conversation in which its lead reviews it now.
    #[serde(default)]
    pub review: Option<Uuid>,
    /// When it was last accepted; a repeating task counts from here.
    #[serde(default)]
    pub done_at: Option<u64>,
}

/// One product and the crew working on it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Agency {
    pub project_id: Uuid,
    /// What the user wants to make, in their words.
    pub idea: String,
    pub autonomy: Autonomy,
    pub stage: Stage,
    /// The stage is done and a person opens the next one.
    pub waiting: bool,
    pub paused: bool,
    pub team_id: Uuid,
    pub crew: Vec<CrewMember>,
    pub tasks: Vec<AgencyTask>,
    pub started_at: u64,
}

/// What a person asks for when they start one.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgencyStart {
    pub project_id: Uuid,
    pub idea: String,
    /// Where the product is now: an idea, built but not online, or live.
    pub from: Stage,
    pub autonomy: Autonomy,
    /// Harnesses to use, best first. With two, reviewers get the second one,
    /// so work is checked by another model than the one that made it.
    pub harnesses: Vec<AgencyHarness>,
}
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgencyHarness {
    pub provider: crate::model::ProviderKind,
    pub account_id: Option<Uuid>,
    /// What this sign-in can use. A harness's own default may name a model the
    /// account has no access to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
}

/// One thing the engine does next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Move {
    /// Its turn has come.
    Start(Uuid),
    /// A finished task goes to the lead of whoever did it.
    Review(Uuid),
    /// It is time for a repeating task again.
    Repeat(Uuid),
    /// Every task of the stage is closed.
    CloseStage,
}

impl Agency {
    pub fn member(&self, agent: Uuid) -> Option<&CrewMember> {
        self.crew.iter().find(|member| member.agent_id == agent)
    }
    pub fn task(&self, id: Uuid) -> Option<&AgencyTask> {
        self.tasks.iter().find(|task| task.task_id == id)
    }
    /// Who reviews the work of `agent`: the one they report to.
    pub fn lead_of(&self, agent: Uuid) -> Option<Uuid> {
        self.member(agent)?.reports_to
    }
    /// Nothing it waits for is still open. Removed and canceled tasks do not
    /// hold anyone up.
    fn unblocked(&self, task: &AgencyTask, board: &[BoardTask]) -> bool {
        task.after.iter().all(|id| {
            board
                .iter()
                .find(|other| other.id == *id)
                .is_none_or(|other| other.state.closed())
        })
    }
    /// Tasks whose turn has come but that only a person may start.
    pub fn asks(&self, board: &[BoardTask]) -> Vec<Uuid> {
        if self.paused {
            return Vec::new();
        }
        self.tasks
            .iter()
            .filter(|task| task.careful && task.stage <= self.stage && self.unblocked(task, board))
            .filter(|task| {
                board
                    .iter()
                    .any(|other| other.id == task.task_id && other.state == BoardState::Backlog)
            })
            .map(|task| task.task_id)
            .collect()
    }
    /// How far a stage is: closed tasks out of all of them.
    pub fn progress(&self, stage: Stage, board: &[BoardTask]) -> (usize, usize) {
        let tasks = self
            .tasks
            .iter()
            .filter(|task| task.stage == stage)
            .filter_map(|task| board.iter().find(|other| other.id == task.task_id));
        tasks.fold((0, 0), |(done, all), task| {
            (done + usize::from(task.state.closed()), all + 1)
        })
    }

    /// What to do next. It depends only on what is saved, so asking twice, or
    /// after a restart, gives the same answer.
    pub fn moves(&self, board: &[BoardTask], now: u64) -> Vec<Move> {
        if self.paused {
            return Vec::new();
        }
        let find = |id: Uuid| board.iter().find(|task| task.id == id);
        let mut moves = Vec::new();
        for task in &self.tasks {
            let Some(saved) = find(task.task_id) else {
                continue;
            };
            match saved.state {
                BoardState::Backlog
                    if task.stage <= self.stage
                        && !task.careful
                        && saved.owner.is_some()
                        && self.unblocked(task, board) =>
                {
                    moves.push(Move::Start(saved.id));
                }
                BoardState::Review
                    if self.autonomy != Autonomy::EveryTask
                        && !task.careful
                        && task.review.is_none()
                        // Nobody is above the head of the agency. It has the
                        // last word only when the owner wanted it that way.
                        && saved.owner.is_some_and(|owner| {
                            self.lead_of(owner).is_some()
                                || self.autonomy == Autonomy::OnlyCareful
                        }) =>
                {
                    moves.push(Move::Review(saved.id));
                }
                // Repeating work goes on once everything before it is behind us.
                BoardState::Done
                    if self.stage == Stage::Care
                        && task.every_days.is_some_and(|days| {
                            let done = task.done_at.unwrap_or(saved.updated_at);
                            now >= done.saturating_add(u64::from(days) * DAY)
                        }) =>
                {
                    moves.push(Move::Repeat(saved.id));
                }
                _ => {}
            }
        }
        let (done, all) = self.progress(self.stage, board);
        if !self.waiting && done == all && self.stage.next().is_some() {
            moves.push(Move::CloseStage);
        }
        moves
    }
}

/// A task an agent planned.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlannedTask {
    pub title: String,
    pub role: String,
    #[serde(default)]
    pub detail: String,
    /// Titles of earlier tasks in the same list.
    #[serde(default)]
    pub after: Vec<String>,
}
/// How an agent is told to list tasks, so [`planned`] can read them.
pub const PLAN_FORMAT: &str = "End your answer itself, not a file, with the tasks as one block that starts with ```ion-tasks and holds a JSON list. Each has `title`, `role` (one of: ROLES), `detail` (what to do and how to tell it is done) and `after` (titles of tasks in this list that must be finished first). At most 12, as few as the work needs, each small enough to finish in one sitting. List only what has to be made. Others already have these tasks, so leave them out: OTHERS. Leave out anything that needs other people.";

/// The tasks in an answer; `None` when it has no list that can be read.
pub fn planned(answer: &str, roles: &[&str]) -> Option<Vec<PlannedTask>> {
    let start = answer.rfind("```ion-tasks")?;
    let body = answer[start..].split_once('\n')?.1;
    let body = body.split("```").next()?;
    let mut tasks: Vec<PlannedTask> = serde_json::from_str(body.trim()).ok()?;
    tasks.retain(|task| !task.title.trim().is_empty() && roles.contains(&task.role.as_str()));
    tasks.truncate(MAX_PLANNED);
    let titles: Vec<String> = tasks.iter().map(|task| task.title.clone()).collect();
    for (index, task) in tasks.iter_mut().enumerate() {
        // Only earlier ones, so a plan can never wait for itself.
        task.after.retain(|title| titles[..index].contains(title));
    }
    (!tasks.is_empty()).then_some(tasks)
}

#[cfg(test)]
mod tests;
