//! Durable workspace definitions shared by desktop, phone, and daemon.
use crate::model::ProviderKind;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ControlSnapshot {
    pub revision: u64,
    pub records: Vec<ControlRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ControlRecord {
    Agent(AgentProfile),
    Team(Team),
    Workflow(Workflow),
    Routine(Routine),
    Artifact(Artifact),
    Action(WorkspaceAction),
}
impl ControlRecord {
    pub fn id(&self) -> Uuid {
        match self {
            Self::Agent(v) => v.id,
            Self::Team(v) => v.id,
            Self::Workflow(v) => v.id,
            Self::Routine(v) => v.id,
            Self::Artifact(v) => v.id,
            Self::Action(v) => v.id,
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Agent(_) => "agent",
            Self::Team(_) => "team",
            Self::Workflow(_) => "workflow",
            Self::Routine(_) => "routine",
            Self::Artifact(_) => "artifact",
            Self::Action(_) => "action",
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Agent(v) => &v.name,
            Self::Team(v) => &v.name,
            Self::Workflow(v) => &v.name,
            Self::Routine(v) => &v.name,
            Self::Artifact(v) => &v.name,
            Self::Action(v) => &v.title,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentProfile {
    pub id: Uuid,
    pub name: String,
    pub expertise: String,
    pub instructions: String,
    pub provider: ProviderKind,
    /// Which saved sign-in this agent uses; `None` is the harness's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub account_id: Option<Uuid>,
    pub model: Option<String>,
    #[serde(default)]
    pub expected_output: String,
    #[serde(default)]
    pub execution: crate::teams::AgentExecution,
    #[serde(default)]
    pub access: crate::teams::AgentAccess,
    #[serde(default = "crate::teams::default_agent_concurrency")]
    pub max_parallel_tasks: u16,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub id: Uuid,
    pub name: String,
    pub objective: String,
    /// Defaults for new runs; an existing run retains its independently pinned limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limits: Option<crate::teams::TeamRunLimits>,
    pub members: Vec<TeamMember>,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TeamMember {
    pub agent_id: Uuid,
    pub parent_id: Option<Uuid>,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Workflow {
    pub id: Uuid,
    pub name: String,
    pub project_id: Uuid,
    pub prompt: String,
    pub stages: Vec<WorkflowStage>,
    #[serde(default)]
    pub limits: Option<crate::teams::TeamRunLimits>,
}
/// Who does a stage's work.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StageAction {
    /// A saved team delegates, reviews and reports, through Ion's own tools.
    #[default]
    Team,
    /// One agent works in the run's Git worktree with its harness's own tools,
    /// skills and connected servers. It is an ordinary task the user can open.
    Agent { agent_id: Uuid },
    /// Ion runs exact commands in the run's worktree. Every one must exit with
    /// 0, so a model can never claim a check passed.
    Check { commands: Vec<StageCommand> },
    /// Several agents work at the same time, each in its own copy of the run's
    /// files. Ion joins their changes when all of them have finished.
    Together { branches: Vec<StageBranch> },
}
pub const MIN_BRANCHES: usize = 2;
pub const MAX_BRANCHES: usize = 6;
/// One agent's part of a stage that several share.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StageBranch {
    pub agent_id: Uuid,
    pub instructions: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StageCommand {
    /// Program and literal arguments. Nothing is passed through a shell.
    pub argv: Vec<String>,
    pub timeout_seconds: u32,
}
impl StageCommand {
    /// The command as a person types it; [`Self::parse`] reads it back.
    pub fn display(&self) -> String {
        self.argv
            .iter()
            .map(|arg| {
                let plain = !arg.is_empty()
                    && !arg.contains(|c: char| c.is_whitespace() || "\"'&|;<>`".contains(c));
                match (plain, arg.contains('"')) {
                    (true, _) => arg.clone(),
                    (false, false) => format!("\"{arg}\""),
                    (false, true) => format!("'{arg}'"),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
    /// Read commands joined by `&&`. Quotes group words; nothing else has a
    /// special meaning, so shell syntax is refused rather than run literally.
    pub fn parse(text: &str, timeout_seconds: u32) -> Result<Vec<Self>, String> {
        let mut commands = Vec::new();
        let mut argv: Vec<String> = Vec::new();
        let mut word: Option<String> = None;
        let mut chars = text.chars().peekable();
        let mut finish = |argv: &mut Vec<String>| {
            if argv.is_empty() {
                return Err("Write a command on both sides of &&".to_owned());
            }
            commands.push(Self {
                argv: std::mem::take(argv),
                timeout_seconds,
            });
            Ok(())
        };
        while let Some(c) = chars.next() {
            match c {
                '"' | '\'' => {
                    let word = word.get_or_insert_default();
                    loop {
                        match chars.next() {
                            Some(next) if next == c => break,
                            Some(next) => word.push(next),
                            None => return Err(format!("Close the {c} quote")),
                        }
                    }
                }
                '&' if chars.next_if_eq(&'&').is_some() => {
                    argv.extend(word.take());
                    finish(&mut argv)?;
                }
                '&' | '|' | ';' | '<' | '>' | '`' => {
                    return Err(format!(
                        "\"{c}\" needs a shell. Put it in a script and run the script"
                    ));
                }
                c if c.is_whitespace() => argv.extend(word.take()),
                c => word.get_or_insert_default().push(c),
            }
        }
        argv.extend(word.take());
        finish(&mut argv)?;
        Ok(commands)
    }
}
impl StageAction {
    pub fn is_team(&self) -> bool {
        *self == Self::Team
    }
    fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Team => Ok(()),
            Self::Agent { agent_id } if agent_id.is_nil() => Err("Choose an agent for this stage"),
            Self::Agent { .. } => Ok(()),
            Self::Together { branches } => {
                if !(MIN_BRANCHES..=MAX_BRANCHES).contains(&branches.len()) {
                    return Err("Between 2 and 6 agents can work side by side");
                }
                if branches.iter().any(|branch| branch.agent_id.is_nil()) {
                    return Err("Choose an agent for each part");
                }
                if branches.iter().any(|branch| {
                    branch.instructions.trim().is_empty() || branch.instructions.len() > 16_000
                }) {
                    return Err("Say what each agent should do in its part");
                }
                Ok(())
            }
            Self::Check { commands } => {
                if commands.is_empty() || commands.len() > 8 {
                    return Err("A check stage runs 1–8 commands");
                }
                for command in commands {
                    if command.argv.is_empty()
                        || command.argv.len() > 64
                        || command.argv[0].trim().is_empty()
                        || command.argv.iter().map(String::len).sum::<usize>() > 8192
                        || command
                            .argv
                            .iter()
                            .any(|arg| arg.chars().any(char::is_control))
                    {
                        return Err(
                            "A check command needs a program and at most 63 plain arguments",
                        );
                    }
                    if !(1..=3600).contains(&command.timeout_seconds) {
                        return Err("A check command may run for 1–3600 seconds");
                    }
                }
                Ok(())
            }
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStage {
    #[serde(default, skip_serializing_if = "StageAction::is_team")]
    pub action: StageAction,
    /// How often this stage may send work back to an earlier one. Without it
    /// every link goes forward, so a run always ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_rounds: Option<u8>,
    /// Copy the last completed stage's receipted code into this stage's isolated workspace.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inherit_workspace: bool,
    /// Opt-in retries of confirmed failures before effects; old workflows keep it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub retry: Option<WorkflowRetryPolicy>,
    pub title: String,
    pub instructions: String,
    pub requires_decision: bool,
    /// Explicit team per stage. Legacy drafts remain editable but cannot run until assigned.
    #[serde(default)]
    pub team_id: Option<Uuid>,
    /// One generated document of each selected format before this stage can complete.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_formats: Vec<String>,
    #[serde(default, skip_serializing_if = "WorkflowTransition::is_default")]
    pub transition: WorkflowTransition,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowRetryPolicy {
    /// Includes the initial assignment attempt; stricter team/workflow caps apply.
    pub max_attempts: u8,
    pub delay_seconds: u16,
}
impl WorkflowRetryPolicy {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(2..=3).contains(&self.max_attempts) || !(1..=300).contains(&self.delay_seconds) {
            return Err("Stage retries allow 2–3 attempts with a 1–300 second delay");
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum WorkflowTarget {
    Stage { index: u16 },
    Finish,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WorkflowTransition {
    #[default]
    Next,
    GoTo {
        target: WorkflowTarget,
    },
    /// Compare one scalar from an original accepted JSON document, never prompt prose.
    DocumentCondition {
        document: String,
        pointer: String,
        equals: serde_json::Value,
        on_match: WorkflowTarget,
        on_mismatch: WorkflowTarget,
    },
    /// Follow a check's exit codes, or an agent's verdict on its own review.
    OnResult {
        on_pass: WorkflowTarget,
        on_fail: WorkflowTarget,
    },
}
impl WorkflowTransition {
    pub fn is_default(&self) -> bool {
        *self == Self::Next
    }
    pub fn targets(&self, index: usize, count: usize) -> Vec<WorkflowTarget> {
        match self {
            Self::Next => vec![if index + 1 < count {
                WorkflowTarget::Stage {
                    index: (index + 1) as u16,
                }
            } else {
                WorkflowTarget::Finish
            }],
            Self::GoTo { target } => vec![*target],
            Self::DocumentCondition {
                on_match,
                on_mismatch,
                ..
            } => vec![*on_match, *on_mismatch],
            Self::OnResult { on_pass, on_fail } => vec![*on_pass, *on_fail],
        }
    }
}
impl Workflow {
    /// Every run ends: links go forward, except that a conditional stage may
    /// return to an earlier one for a limited number of rounds.
    pub fn validate_graph(&self) -> Result<(), &'static str> {
        if self.stages.is_empty() || self.stages.len() > 24 {
            return Err("Use 1–24 workflow stages");
        }
        let mut reachable = vec![false; self.stages.len()];
        reachable[0] = true;
        for (index, stage) in self.stages.iter().enumerate() {
            stage.document_contract()?;
            stage.action.validate()?;
            if !stage.action.is_team()
                && (stage.inherit_workspace
                    || stage.retry.is_some()
                    || !stage.required_formats.is_empty())
            {
                return Err(
                    "Inherited code, retries and required documents apply to team stages only",
                );
            }
            if matches!(stage.transition, WorkflowTransition::OnResult { .. })
                && matches!(stage.action, StageAction::Together { .. })
            {
                return Err(
                    "Add a check or a review after agents work side by side; that decides pass or fail",
                );
            }
            match (&stage.transition, stage.action.is_team()) {
                (WorkflowTransition::OnResult { .. }, true) => {
                    return Err("A pass or fail route needs a check or agent stage");
                }
                (WorkflowTransition::DocumentCondition { .. }, false) => {
                    return Err("A document condition needs a team stage");
                }
                _ => {}
            }
            if index == 0 && stage.inherit_workspace {
                return Err("The first stage cannot inherit code; disable Inherit code");
            }
            if let Some(retry) = stage.retry {
                retry.validate()?;
            }
            if let WorkflowTransition::DocumentCondition {
                document,
                pointer,
                equals,
                ..
            } = &stage.transition
            {
                if document.is_empty()
                    || document.len() > 128
                    || document.trim() != document
                    || document.contains(['/', '\\'])
                    || !document.ends_with(".json")
                {
                    return Err(
                        "A workflow condition needs an exact JSON document name, without a path",
                    );
                }
                if pointer.is_empty()
                    || pointer.len() > 256
                    || !pointer.starts_with('/')
                    || pointer.chars().any(char::is_control)
                {
                    return Err("Use a JSON pointer such as /release/ready (up to 256 bytes)");
                }
                let mut chars = pointer.chars();
                while let Some(c) = chars.next() {
                    if c == '~' && !matches!(chars.next(), Some('0' | '1')) {
                        return Err("JSON pointers escape ~ as ~0 and / as ~1");
                    }
                }
                if equals.is_array()
                    || equals.is_object()
                    || equals.as_str().is_some_and(|v| v.len() > 256)
                {
                    return Err("A workflow condition compares a JSON scalar of at most 256 bytes");
                }
            }
            let targets = stage.transition.targets(index, self.stages.len());
            let goes_back = |target: &WorkflowTarget| matches!(target, WorkflowTarget::Stage { index: to } if usize::from(*to) <= index);
            let back = targets.iter().filter(|target| goes_back(target)).count();
            match stage.max_rounds {
                Some(rounds) if !(1..=20).contains(&rounds) => {
                    return Err("A loop allows 1–20 rounds");
                }
                Some(_) if back == 0 => {
                    return Err(
                        "A round limit applies only to a stage that returns to an earlier one",
                    );
                }
                None if back > 0 => {
                    return Err(
                        "Workflow links must name a later stage, unless the stage has a round limit",
                    );
                }
                _ => {}
            }
            if back == targets.len() {
                return Err("A loop needs a way out: one of its two routes must go forward");
            }
            for target in &targets {
                if let WorkflowTarget::Stage { index: target } = target {
                    let target = usize::from(*target);
                    if target >= self.stages.len() {
                        return Err("A workflow link names a stage that does not exist");
                    }
                    if reachable[index] {
                        reachable[target] = true;
                    }
                }
            }
        }
        if reachable.iter().any(|v| !*v) {
            return Err("Every workflow stage must be reachable from the first stage");
        }
        Ok(())
    }
}
pub const WORKFLOW_DOCUMENT_FORMATS: &[&str] = &[
    "html", "md", "txt", "csv", "json", "pdf", "svg", "xml", "yaml", "yml", "docx", "xlsx", "pptx",
    "png",
];
impl WorkflowStage {
    pub fn document_contract(&self) -> Result<crate::teams::OutputContract, &'static str> {
        if self.required_formats.len() > WORKFLOW_DOCUMENT_FORMATS.len()
            || self
                .required_formats
                .iter()
                .any(|f| !WORKFLOW_DOCUMENT_FORMATS.contains(&f.as_str()))
        {
            return Err(
                "Workflow document requirements support HTML, Markdown, text, CSV and JSON",
            );
        }
        if self
            .required_formats
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != self.required_formats.len()
        {
            return Err("Duplicate required workflow document format");
        }
        let mut required_formats = self.required_formats.clone();
        if matches!(
            self.transition,
            WorkflowTransition::DocumentCondition { .. }
        ) && !required_formats.iter().any(|f| f == "json")
        {
            required_formats.push("json".into());
        }
        Ok(crate::teams::OutputContract {
            minimum_documents: required_formats.len() as u16,
            required_formats,
            ..Default::default()
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CalendarSchedule {
    pub time_zone: String,
    pub hour: u8,
    pub minute: u8,
    pub recurrence: CalendarRecurrence,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", deny_unknown_fields, rename_all = "camelCase")]
pub enum CalendarRecurrence {
    Daily,
    /// Monday = 0 through Sunday = 6.
    Weekly {
        days: Vec<u8>,
    },
    /// Calendar days 1 through 31; unavailable dates are skipped.
    Monthly {
        days: Vec<u8>,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MissedRunPolicy {
    #[default]
    RunLatest,
    Skip,
}
impl MissedRunPolicy {
    pub fn is_default(&self) -> bool {
        *self == Self::RunLatest
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OverlapPolicy {
    #[default]
    Skip,
    Allow,
}
impl OverlapPolicy {
    pub fn is_default(&self) -> bool {
        *self == Self::Skip
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RoutineScheduleRequest {
    pub interval_minutes: u32,
    pub calendar: Option<CalendarSchedule>,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledFire {
    pub at: u64,
    pub display: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RoutineSchedulePreview {
    pub observed_at: u64,
    pub time_zone: String,
    pub fires: Vec<ScheduledFire>,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RoutineTrigger {
    pub interval_minutes: u32,
    pub calendar: Option<CalendarSchedule>,
    pub missed_run_policy: MissedRunPolicy,
    pub overlap_policy: OverlapPolicy,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: Uuid,
    pub name: String,
    pub project_id: Uuid,
    pub instructions: String,
    pub interval_minutes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub calendar: Option<CalendarSchedule>,
    #[serde(default, skip_serializing_if = "MissedRunPolicy::is_default")]
    pub missed_run_policy: MissedRunPolicy,
    #[serde(default, skip_serializing_if = "OverlapPolicy::is_default")]
    pub overlap_policy: OverlapPolicy,
    pub paused: bool,
    pub next_run: u64,
    pub provider: ProviderKind,
    #[serde(default)]
    pub team_id: Option<Uuid>,
    #[serde(default)]
    pub workflow_id: Option<Uuid>,
    #[serde(default)]
    pub last_error: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub id: Uuid,
    pub name: String,
    pub project_id: Option<Uuid>,
    pub task_id: Option<Uuid>,
    pub reference: String,
    pub format: String,
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub evidence: Option<ArtifactEvidence>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ArtifactOrigin {
    #[default]
    AgentGenerated,
    AgentEdit,
    TeamAssignment,
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactProvenance {
    pub origin: ArtifactOrigin,
    pub turn_id: Option<Uuid>,
    pub activity_id: Option<String>,
    pub source_path: Option<String>,
    pub run_id: Option<Uuid>,
    pub assignment_id: Option<Uuid>,
    pub agent_id: Option<Uuid>,
    pub request_id: Option<Uuid>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactEvidence {
    pub version: u16,
    pub bytes: u64,
    pub sha256: String,
    pub producer: ArtifactProvenance,
}
impl ArtifactEvidence {
    pub fn from_bytes(bytes: &[u8], producer: ArtifactProvenance) -> Self {
        use sha2::{Digest, Sha256};
        Self {
            version: 1,
            bytes: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
            producer,
        }
    }
    pub fn matches(&self, bytes: &[u8]) -> bool {
        use sha2::{Digest, Sha256};
        self.version == 1
            && self.bytes > 0
            && self.bytes <= 16 * 1024 * 1024
            && self.bytes == bytes.len() as u64
            && format!("{:x}", Sha256::digest(bytes)) == self.sha256
    }
}

/// Agent proposals are durable. Accepting one never silently starts a task.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceAction {
    pub id: Uuid,
    pub project_id: Uuid,
    pub task_id: Uuid,
    pub title: String,
    pub detail: String,
    pub action_kind: WorkspaceActionKind,
    pub status: WorkspaceActionStatus,
    pub created_at: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceActionKind {
    ProposedTask,
    Decision,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceActionStatus {
    Pending,
    Accepted,
    Declined,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRoute {
    pub target: WorkflowTarget,
    pub artifact_id: Option<Uuid>,
    pub sha256: Option<String>,
    pub matched: Option<bool>,
}
/// Metadata-only automation projection; pinned profile bodies remain private.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AutomationStatus {
    Running,
    WaitingDecision,
    Blocked,
    Completed,
    Canceled,
    Skipped,
}
/// What the user is being asked when a run waits on a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum StageGate {
    /// The workflow asks before this stage starts.
    Start,
    /// These exact commands have not run in this project before.
    Commands,
    /// The stage failed or was interrupted; approval runs it again.
    RunAgain,
    /// The round limit was reached; approval allows one more round.
    AnotherRound,
}
/// How an agent or check stage ended. Team results stay in their own run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StageOutcome {
    pub passed: bool,
    /// Bounded evidence, handed to the next stage as data.
    pub summary: String,
    pub finished_at: u64,
}
/// The conversation of one agent in a step shared by several. It follows from
/// the attempt, so the work and its tokens can be found again.
pub fn branch_task(stage_task: Uuid, branch: usize) -> Uuid {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"ion-branch-task-v1");
    hash.update(stage_task.as_bytes());
    hash.update((branch as u64).to_le_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash.finalize()[..16]);
    uuid::Builder::from_random_bytes(bytes).into_uuid()
}
/// A finished pass through a loop, kept when its stages start again.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRound {
    /// Index of the first stage in `stages`.
    pub first_stage: u16,
    pub stages: Vec<AutomationStage>,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AutomationStage {
    #[serde(default, skip_serializing_if = "StageAction::is_team")]
    pub action: StageAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_rounds: Option<u8>,
    /// The runtime started this attempt, so a restart must not assume otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub launched: bool,
    /// When this attempt began and ended. Runs from before Ion kept them have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub started_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub finished_at: Option<u64>,
    /// Rounds this stage has already sent back.
    #[serde(default)]
    pub rounds: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub gate: Option<StageGate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub outcome: Option<StageOutcome>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inherit_workspace: bool,
    /// The actually completed predecessor, never an unselected branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub workspace_from: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub retry: Option<WorkflowRetryPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub route: Option<AutomationRoute>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skipped: bool,
    #[serde(default, skip_serializing_if = "WorkflowTransition::is_default")]
    pub transition: WorkflowTransition,
    pub title: String,
    pub instructions: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_formats: Vec<String>,
    pub team_id: Uuid,
    pub team_run_id: Uuid,
    pub task_id: Uuid,
    pub requires_decision: bool,
    pub approved: bool,
    pub started: bool,
    pub completed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRun {
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trigger: Option<RoutineTrigger>,
    pub name: String,
    pub project_id: Uuid,
    pub workflow_id: Option<Uuid>,
    pub routine_id: Option<Uuid>,
    pub definition_revision: u64,
    pub revision: u64,
    pub created_at: u64,
    pub scheduled_at: Option<u64>,
    pub deadline: u64,
    pub status: AutomationStatus,
    pub reason: Option<String>,
    pub current_stage: u16,
    pub stages: Vec<AutomationStage>,
    /// The Git worktree shared by this run's agent and check stages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub worktree: Option<AutomationWorktree>,
    /// Earlier passes through this run's loops, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<AutomationRound>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AutomationWorktree {
    pub path: std::path::PathBuf,
    pub branch: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AutomationPage {
    pub runs: Vec<AutomationRun>,
    pub next_cursor: Option<Uuid>,
    pub pending_count: u32,
}

#[cfg(test)]
mod loop_tests {
    use super::*;

    fn check() -> StageAction {
        StageAction::Check {
            commands: vec![StageCommand {
                argv: vec!["cargo".into(), "test".into()],
                timeout_seconds: 600,
            }],
        }
    }
    fn agent() -> StageAction {
        StageAction::Agent {
            agent_id: Uuid::new_v4(),
        }
    }
    #[test]
    fn side_by_side_work_names_every_part_and_leaves_the_verdict_to_the_next_stage() {
        let part = |instructions: &str| StageBranch {
            agent_id: Uuid::new_v4(),
            instructions: instructions.into(),
        };
        let mut workflow = build_loop();
        workflow.stages[0].action = StageAction::Together {
            branches: vec![part("API"), part("Page")],
        };
        assert!(workflow.validate_graph().is_ok());
        for branches in [
            vec![part("alone")],
            vec![part("API"), part(" ")],
            (0..7).map(|_| part("x")).collect(),
        ] {
            let mut invalid = workflow.clone();
            invalid.stages[0].action = StageAction::Together { branches };
            assert!(invalid.validate_graph().is_err());
        }
        // Agents that build side by side do not judge their own work.
        workflow.stages[1].action = workflow.stages[0].action.clone();
        assert!(workflow.validate_graph().is_err());
    }
    fn on_result(pass: WorkflowTarget, fail: u16) -> WorkflowTransition {
        WorkflowTransition::OnResult {
            on_pass: pass,
            on_fail: WorkflowTarget::Stage { index: fail },
        }
    }
    /// Build, check and review, where either gate sends work back to Build.
    fn build_loop() -> Workflow {
        Workflow {
            id: Uuid::new_v4(),
            name: "Feature".into(),
            project_id: Uuid::new_v4(),
            prompt: "Ship it".into(),
            limits: None,
            stages: vec![
                WorkflowStage {
                    action: agent(),
                    ..Default::default()
                },
                WorkflowStage {
                    action: check(),
                    max_rounds: Some(5),
                    transition: on_result(WorkflowTarget::Stage { index: 2 }, 0),
                    ..Default::default()
                },
                WorkflowStage {
                    action: agent(),
                    max_rounds: Some(3),
                    transition: on_result(WorkflowTarget::Finish, 0),
                    ..Default::default()
                },
            ],
        }
    }

    #[test]
    fn a_bounded_loop_is_valid_and_survives_the_wire() {
        let workflow = build_loop();
        workflow.validate_graph().unwrap();
        let json = serde_json::to_string(&workflow).unwrap();
        let read: Workflow = serde_json::from_str(&json).unwrap();
        read.validate_graph().unwrap();
        assert_eq!(read.stages[1].action, workflow.stages[1].action);
    }

    #[test]
    fn a_loop_always_has_a_limit_and_a_way_out() {
        let mut unlimited = build_loop();
        unlimited.stages[1].max_rounds = None;
        assert!(unlimited.validate_graph().is_err());
        let mut no_exit = build_loop();
        no_exit.stages[2].transition = on_result(WorkflowTarget::Stage { index: 1 }, 0);
        assert!(no_exit.validate_graph().is_err());
        let mut jump_back = build_loop();
        jump_back.stages[2].transition = WorkflowTransition::GoTo {
            target: WorkflowTarget::Stage { index: 0 },
        };
        assert!(jump_back.validate_graph().is_err());
        let mut too_many = build_loop();
        too_many.stages[1].max_rounds = Some(21);
        assert!(too_many.validate_graph().is_err());
    }

    #[test]
    fn team_only_and_check_only_options_do_not_mix() {
        let mut team = build_loop();
        team.stages[1].action = StageAction::Team;
        assert!(team.validate_graph().is_err());
        let mut inherits = build_loop();
        inherits.stages[1].inherit_workspace = true;
        assert!(inherits.validate_graph().is_err());
        let mut empty = build_loop();
        empty.stages[1].action = StageAction::Check { commands: vec![] };
        assert!(empty.validate_graph().is_err());
    }

    #[test]
    fn command_text_reads_back_and_refuses_shell_syntax() {
        let read = |text: &str| StageCommand::parse(text, 60);
        let commands = read("cargo fmt --check && npm run test -- --name \"a b\" ''").unwrap();
        assert_eq!(commands[0].argv, ["cargo", "fmt", "--check"]);
        assert_eq!(
            commands[1].argv,
            ["npm", "run", "test", "--", "--name", "a b", ""]
        );
        for command in commands {
            assert_eq!(read(&command.display()).unwrap(), vec![command]);
        }
        let windows = read(r"tools\check.exe --out C:\temp").unwrap();
        assert_eq!(windows[0].argv[0], r"tools\check.exe");
        for text in [
            "", "a &&", "&& a", "a | b", "a > b", "a; b", "a & b", "\"open",
        ] {
            assert!(read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn existing_definitions_and_runs_keep_their_meaning() {
        let stage: WorkflowStage = serde_json::from_value(serde_json::json!({
            "title": "Review", "instructions": "", "requiresDecision": false
        }))
        .unwrap();
        assert!(stage.action.is_team() && stage.max_rounds.is_none());
        let saved = serde_json::to_value(&stage).unwrap();
        assert!(saved.get("action").is_none() && saved.get("maxRounds").is_none());
    }
}
