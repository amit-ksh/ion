use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;
use uuid::Uuid;

use crate::attachments::{AttachmentUpload, StoredAttachment};
use crate::computer_use::ComputerPermissions;
use crate::model::{
    AgentSession, GoalOperation, Project, ProviderKind, ProviderProbe, ProviderResumeCursor,
    ProviderSessionHistory, ProviderSessionSummary, UserInputAnswer,
};
use crate::persistence::{ComposerDraftChange, ComposerDrafts, SessionMessageMatch};
use crate::provider_session::{ProviderSessionFork, ProviderSessionForkRequest};
use crate::settings::DaemonSettings;
use crate::skills::SkillsCatalog;
use crate::usage::PlanUsage;
use crate::usage_history::{UsageHistory, UsageWindow};
use crate::workspace::{WorkspaceOperation, WorkspaceResult};

pub const PROTOCOL_VERSION: u32 = 58;
pub const MAX_WIRE_MESSAGE_BYTES: usize = 48 * 1024 * 1024;
pub const DAEMON_TOKEN_ENV: &str = "WAKU_DAEMON_TOKEN";
pub const DAEMON_ADDRESS_ENV: &str = "WAKU_DAEMON_ADDRESS";
pub const APP_EXECUTABLE_ENV: &str = "WAKU_APP_EXECUTABLE";

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DaemonReady {
    pub address: String,
    pub protocol_version: u32,
    pub pid: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ClientMessage {
    Hello {
        protocol_version: u32,
        token: String,
        client_id: Uuid,
        #[serde(default)]
        resume_from: Vec<ReplayCursor>,
    },
    Request(Request),
    Shutdown,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub request_id: Uuid,
    pub session_id: Uuid,
    pub runtime_id: Uuid,
    pub command: Command,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReplayCursor {
    pub session_id: Uuid,
    pub runtime_id: Uuid,
    /// Identifies the daemon process that assigned `sequence`.
    pub epoch: Uuid,
    pub sequence: u64,
}

/// The shared Git copy of a project.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectOrigin {
    /// Never holds a password or token.
    pub address: String,
    /// Some work here is not in the shared copy yet.
    pub unshared: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Command {
    /// Resolve the daemon-owned provider runtime for an existing task.
    ///
    /// Clients use this after reconnecting or opening the same daemon from a
    /// second app. It observes the session actor without starting, replacing,
    /// or otherwise mutating the provider process.
    AttachSession,
    Start {
        options: WireDriverStartOptions,
    },
    Prompt {
        prompt: String,
        /// The ids the submitting client already gave this turn and its user
        /// message. The daemon republishes them with the submission so every
        /// other client attached to the runtime mirrors the same rows instead
        /// of minting its own; older clients omit them and the daemon mints.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<Uuid>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<Uuid>,
    },
    Steer {
        prompt: String,
    },
    Cancel,
    CancelComputerUse,
    RefreshBackgroundWork,
    StopBackgroundWork {
        key: Value,
        control_id: String,
    },
    Respond {
        request_id: String,
        option_id: String,
    },
    RespondUserInput {
        request_id: String,
        answers: Vec<UserInputAnswer>,
    },
    /// Ask the live provider runtime to read or mutate its persisted thread
    /// goal. Fire-and-forget: the outcome arrives as a `goalUpdated` driver
    /// event, or an `error` event when the provider refuses.
    Goal {
        operation: GoalOperation,
    },
    RunComputerTool {
        request: WireComputerToolRequest,
    },
    RejectComputerTool {
        request: WireComputerToolRequest,
        reason: String,
    },
    ApplyOptions {
        options: WireSessionOptions,
    },
    Rollback {
        turns: usize,
    },
    Fork {
        turns_to_remove: usize,
    },
    GetSettings,
    UpdateSettings {
        settings: DaemonSettings,
    },
    ProbeProvider {
        provider: ProviderKind,
        binary_override: Option<String>,
        discover_models: bool,
        probe_version: bool,
    },
    FetchPlanUsage {
        provider: ProviderKind,
        binary_override: Option<String>,
        cli_version: Option<String>,
        #[serde(default)]
        account_id: Option<Uuid>,
    },
    /// Goals, tasks, paused agents and budgets, for one project or all.
    LoadBoard {
        project_id: Option<Uuid>,
    },
    SaveGoal {
        goal: crate::board::Goal,
    },
    RemoveGoal {
        id: Uuid,
    },
    /// Create a task without a revision, or change the one that has it.
    /// `start` also hands it to its owner.
    SaveBoardTask {
        task: crate::board::BoardTaskEdit,
        expected_revision: Option<u64>,
        start: bool,
    },
    /// Move a task by hand. A message may go with work sent back to its agent.
    MoveBoardTask {
        id: Uuid,
        expected_revision: u64,
        state: crate::board::BoardState,
        message: Option<String>,
    },
    StopBoardTask {
        id: Uuid,
    },
    RemoveBoardTask {
        id: Uuid,
        expected_revision: u64,
    },
    /// A paused agent finishes what it is doing and starts nothing new.
    PauseAgent {
        agent_id: Uuid,
        paused: bool,
    },
    /// Give an agent's open tasks to another one, or to you. A task being
    /// worked on stays where it is.
    ReassignAgentTasks {
        from: Uuid,
        to: Option<Uuid>,
    },
    SaveWorkBudget {
        scope: crate::board::BudgetScope,
        id: Uuid,
        budget: crate::board::WorkBudget,
    },
    /// Allow work past a used-up budget until this month ends.
    OverrideWorkBudget {
        scope: crate::board::BudgetScope,
        id: Uuid,
        allow: bool,
    },
    /// Saved model servers with what each one offers right now.
    ListModelServers,
    /// Add a server, or change the one with this ID. No key keeps the saved
    /// one; an empty key removes it.
    SaveModelServer {
        server: crate::model_servers::ModelServer,
        key: Option<crate::model_servers::SecretText>,
    },
    RemoveModelServer {
        id: Uuid,
    },
    /// Saved sign-ins with who is signed in, plus logins found on this computer.
    ListHarnessAccounts,
    /// Add an account, or rename the one with this `id`.
    SaveHarnessAccount {
        id: Option<Uuid>,
        provider: ProviderKind,
        name: String,
        /// An existing folder to use; omitted, Ion makes an empty one.
        directory: Option<PathBuf>,
    },
    /// Forget an account. Its folder and login are left untouched.
    RemoveHarnessAccount {
        id: Uuid,
    },
    /// Open the harness's own browser sign-in for this account.
    SignInHarnessAccount {
        provider: ProviderKind,
        account_id: Option<Uuid>,
    },
    CancelHarnessSignIn {
        provider: ProviderKind,
        account_id: Option<Uuid>,
    },
    ProbeComputerPermissions {
        prompt: bool,
    },
    /// A short, explicitly initiated phone recording. The daemon host runs
    /// local NeMo-Speech.cpp; the audio is never sent to a speech API.
    TranscribeWav {
        language: String,
        #[serde(with = "base64_bytes")]
        #[ts(type = "string")]
        bytes: Vec<u8>,
    },
    LoadUsageHistory {
        window: UsageWindow,
        project_roots: Vec<PathBuf>,
    },
    LoadSkills {
        projects: Vec<(String, PathBuf)>,
    },
    SetSkillsEnabled {
        dirs: Vec<PathBuf>,
        enabled: bool,
    },
    TrashSkills {
        dirs: Vec<PathBuf>,
    },
    ListConnectedMobileDevices,
    LoadTaskState,
    LoadWorkspaceControl,
    LoadInbox,
    LoadInboxNotifications {
        after: Option<u64>,
    },
    LoadCommandResourceUsage {
        project_id: Option<Uuid>,
    },
    ListRemoteExecutions {
        query: crate::remote_control::RemoteExecutionQuery,
    },
    LoadUsageLedger {
        query: crate::usage_ledger::UsageLedgerQuery,
    },
    ListInboxHistory {
        query: crate::inbox::InboxQuery,
    },
    ApplyGatewayInbox {
        request: crate::gateway_inbox::InboxWriteRequest,
    },
    UpdateInboxItem {
        expected_revision: u64,
        key: String,
        action: crate::inbox::InboxAction,
    },
    SetNotificationPolicy {
        expected_revision: u64,
        policy: crate::inbox::NotificationPolicy,
    },
    /// Persist a run queue; this does not start a provider process.
    QueueTeamTask {
        run_id: Uuid,
        project_id: Uuid,
        expected_definition_revision: u64,
        team_id: Uuid,
        source_prompt: String,
        #[serde(default)]
        attachments: Vec<crate::model::MessageAttachment>,
    },
    QueueTeamFollowUp {
        run_id: Uuid,
        message: crate::model::QueuedMessage,
    },
    /// Prepare coordination for an already-persisted idle root task.
    PrepareTeamRun {
        run_id: Uuid,
        expected_definition_revision: u64,
        team_id: Uuid,
        objective: String,
        limits: crate::teams::TeamRunLimits,
        access: crate::teams::AgentAccess,
    },
    ListTeamRuns {
        project_id: Option<Uuid>,
        team_id: Option<Uuid>,
        after: Option<Uuid>,
        limit: usize,
    },
    ListTeamDecisions {
        project_id: Option<Uuid>,
        pending_only: bool,
        after: Option<Uuid>,
        limit: usize,
    },
    ResolveTeamDecision {
        decision_id: Uuid,
        expected_revision: u64,
        approve: bool,
    },
    GetTeamRun {
        run_id: Uuid,
    },
    GetTeamAudit {
        run_id: Uuid,
        after: u64,
        limit: usize,
    },
    GetTeamRecovery {
        run_id: Uuid,
        assignment_id: Uuid,
    },
    ConfirmTeamRecovery {
        run_id: Uuid,
        assignment_id: Uuid,
        attempt_id: Uuid,
        expected_revision: u64,
        confirmation: crate::teams::TeamRecoveryConfirmation,
    },
    PrepareTeamIntegration {
        run_id: Uuid,
        expected_revision: u64,
    },
    ApplyTeamIntegration {
        id: Uuid,
        expected_revision: u64,
    },
    ReconcileTeamIntegration {
        id: Uuid,
        expected_revision: u64,
        keep_changes: bool,
    },
    ResumeTeamAssignment {
        run_id: Uuid,
        assignment_id: Uuid,
        expected_revision: u64,
    },
    StopTeamRun {
        run_id: Uuid,
        expected_revision: u64,
    },
    SaveWorkspaceRecord {
        expected_revision: u64,
        record: crate::control::ControlRecord,
    },
    RemoveWorkspaceRecord {
        expected_revision: u64,
        id: Uuid,
    },
    StartAutomation {
        id: Uuid,
        definition_id: Uuid,
        expected_definition_revision: u64,
    },
    ListAutomationRuns {
        pending_only: bool,
        project_id: Option<Uuid>,
        definition_id: Option<Uuid>,
        after: Option<Uuid>,
        limit: u16,
    },
    GetAutomationRun {
        id: Uuid,
    },
    /// How a workflow's recent runs went, and one change worth trying.
    GetWorkflowInsights {
        id: Uuid,
    },
    ResolveAutomationGate {
        id: Uuid,
        expected_revision: u64,
        stage: u16,
        approved: bool,
    },
    StopAutomation {
        id: Uuid,
        expected_revision: u64,
    },
    SetRoutinePaused {
        id: Uuid,
        expected_revision: u64,
        paused: bool,
    },
    PreviewRoutineSchedule {
        request: crate::control::RoutineScheduleRequest,
    },
    /// Ask an installed harness for a draft. Nothing is saved.
    GenerateWorkflow {
        project_id: Uuid,
        prompt: String,
        provider: ProviderKind,
        account_id: Option<Uuid>,
        model: Option<String>,
    },
    /// Find or clone a project folder on the daemon's computer. `source` is a
    /// path there, or an `https` or `ssh` Git address.
    PrepareProject {
        source: String,
    },
    /// Make an empty project folder with version history.
    CreateProject {
        name: String,
    },
    /// Put a crew to work on a project; see [`crate::agency`].
    StartAgency {
        start: crate::agency::AgencyStart,
    },
    /// Go on to the next stage, after a person has seen this one.
    OpenNextStage {
        project_id: Uuid,
    },
    PauseAgency {
        project_id: Uuid,
        paused: bool,
    },
    SetAgencyAutonomy {
        project_id: Uuid,
        autonomy: crate::agency::Autonomy,
    },
    /// End the plan. Its agents, tasks and files stay.
    EndAgency {
        project_id: Uuid,
    },
    /// Where another computer can get a project's code.
    ReadProjectOrigin {
        project_id: Uuid,
    },
    /// Images, video, audio, 3D files and pages in the project's folder.
    ListProjectAssets {
        project_id: Uuid,
    },
    /// One listed file, answered with `BlobData`.
    ReadProjectAsset {
        project_id: Uuid,
        path: String,
    },
    /// Workflow files in the project's `.ion/workflows` folder.
    /// The kinds of work that can be started here; see [`crate::kits`].
    ListKits {
        project_id: Option<Uuid>,
    },
    ListWorkflowFiles {
        project_id: Uuid,
    },
    /// Open a file or a ready-made loop as an unsaved workflow. Agents it
    /// describes that do not exist yet are saved with this harness.
    OpenWorkflow {
        project_id: Uuid,
        origin: crate::workflow_files::WorkflowOrigin,
        provider: ProviderKind,
        account_id: Option<Uuid>,
        model: Option<String>,
    },
    /// Write a saved workflow into its project, without personal choices.
    ExportWorkflow {
        id: Uuid,
    },
    ImportWorkspaceArtifact {
        expected_revision: u64,
        name: String,
        format: String,
        project_id: Option<Uuid>,
        task_id: Option<Uuid>,
        #[serde(with = "base64_bytes")]
        #[ts(type = "string")]
        bytes: Vec<u8>,
    },
    ListArtifactRetention {
        query: crate::artifact_retention::ArtifactRetentionQuery,
    },
    CleanupArtifact {
        request: crate::artifact_retention::ArtifactCleanupRequest,
    },
    ListArtifactLibrary {
        query: crate::artifact_library::ArtifactLibraryQuery,
    },
    ReadArtifactHtmlManifest {
        query: crate::artifact_library::ArtifactDocumentQuery,
    },
    ReadArtifactHtmlSource {
        query: crate::artifact_library::ArtifactHtmlSourceQuery,
    },
    ReadWorkflowHtml {
        query: crate::html_resources::WorkflowHtmlQuery,
    },
    ReadArtifactDocument {
        query: crate::artifact_library::ArtifactDocumentQuery,
    },
    RenderArtifactPdfPage {
        query: crate::artifact_library::ArtifactPdfQuery,
    },
    ReadWorkflowPdfPage {
        query: crate::gateway_portfolio::pdf::WorkflowPdfQuery,
    },
    ReadWorkspaceArtifact {
        id: Uuid,
    },
    SaveTaskState {
        projects: Vec<Project>,
        live_session_ids: Vec<Uuid>,
        sessions: Vec<AgentSession>,
    },
    /// Explicitly remove one daemon-owned task. Ordinary state saves are
    /// merge-only so a stale client snapshot cannot delete tasks another
    /// client just created.
    RemoveSession,
    /// Explicitly remove an inactive project and its chats. Merge-only saves
    /// cannot express removal by omission.
    RemoveProject {
        project_id: Uuid,
    },
    HydrateSession {
        session_id: Uuid,
    },
    SearchSessionMessages {
        query: String,
        limit: usize,
    },
    /// Where a few tasks stand, without loading their conversations.
    LoadTaskSummaries {
        ids: Vec<Uuid>,
    },
    /// List one provider's resumable CLI conversations on the daemon host.
    ListProviderSessions {
        provider: ProviderKind,
        limit: usize,
    },
    /// Load the user-visible transcript for one provider-native conversation.
    LoadProviderSession {
        cursor: ProviderResumeCursor,
        cwd: PathBuf,
        #[serde(default)]
        account_id: Option<Uuid>,
    },
    LoadComposerDrafts,
    SaveComposerDrafts {
        drafts: ComposerDrafts,
        generation: u64,
    },
    ApplyComposerDraftChanges {
        changes: Vec<ComposerDraftChange>,
    },
    StoreBlob {
        mime_type: String,
        #[serde(with = "base64_bytes")]
        #[ts(type = "string")]
        bytes: Vec<u8>,
    },
    ImportAttachment {
        name: String,
        upload: AttachmentUpload,
    },
    ImportPathAttachment {
        #[ts(type = "string")]
        path: PathBuf,
    },
    ReadBlob {
        reference: String,
    },
    ReadAttachment {
        reference: String,
        path: PathBuf,
    },
    SweepBlobs,
    /// Fork a persisted task through one completed provider turn.
    ///
    /// This is intentionally a daemon-owned operation: provider-native
    /// conversation state, Git checkpoint refs, and SQLite all live on the
    /// daemon host and must move together for remote clients.
    ForkSessionFromResponse {
        turn_count: usize,
    },
    /// Restore a task and its provider conversation to immediately before a
    /// prior user message. The client can then submit the edited replacement
    /// as an ordinary new turn.
    RewindSessionToMessage {
        turn_count: usize,
    },
    ForkProviderSession {
        request: ProviderSessionForkRequest,
    },
    Workspace {
        operation: WorkspaceOperation,
    },
    OpenTerminal {
        #[ts(type = "string")]
        cwd: PathBuf,
        cols: u16,
        rows: u16,
    },
    WriteTerminal {
        #[serde(with = "base64_bytes")]
        #[ts(type = "string")]
        data: Vec<u8>,
    },
    ResizeTerminal {
        cols: u16,
        rows: u16,
    },
    CloseTerminal,
    CloseSession,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WireDriverStartOptions {
    pub provider: String,
    #[serde(default)]
    pub account_id: Option<Uuid>,
    pub binary: PathBuf,
    pub cwd: PathBuf,
    pub mode: String,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub service_tier: Option<String>,
    pub context_window: Option<String>,
    pub agent_preset: Option<String>,
    pub computer_use_enabled: bool,
    pub provider_cursor: Option<Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WireSessionOptions {
    pub mode: String,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub service_tier: Option<String>,
    pub context_window: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WireComputerToolRequest {
    pub call_id: String,
    pub tool: String,
    pub arguments: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WireDriverEvent {
    pub kind: String,
    #[serde(default)]
    pub payload: Value,
}

impl WireDriverEvent {
    pub fn new(kind: impl Into<String>, payload: Value) -> Self {
        Self {
            kind: kind.into(),
            payload,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SequencedEvent {
    pub session_id: Uuid,
    pub runtime_id: Uuid,
    /// Changes whenever the daemon restarts, so a reused runtime id can begin
    /// again at sequence one without being mistaken for an old event.
    pub epoch: Uuid,
    pub sequence: u64,
    pub event: WireDriverEvent,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ServerMessage {
    Hello {
        protocol_version: u32,
        daemon_version: String,
    },
    Rejected {
        message: String,
    },
    Response {
        request_id: Uuid,
        outcome: ResponseOutcome,
    },
    Event(SequencedEvent),
    /// The daemon-owned project/task catalog changed through another client.
    /// Clients should invalidate their lightweight task-state snapshot; live
    /// runtime events continue through [`Self::Event`].
    TaskStateChanged {
        revision: u64,
    },
    ShuttingDown,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ResponseOutcome {
    Ok { payload: ResponsePayload },
    Error { error: RpcError },
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ResponsePayload {
    ConnectedMobileDevices {
        devices: Vec<String>,
    },
    TeamTaskQueued {
        snapshot: crate::teams::TeamRunSnapshot,
        session: AgentSession,
    },
    TeamFollowUpQueued {
        snapshot: crate::teams::TeamRunSnapshot,
    },
    TeamRecovery {
        review: crate::teams::TeamRecoveryReview,
        snapshot: crate::teams::TeamRunSnapshot,
    },
    TeamIntegration {
        review: crate::teams::TeamIntegration,
    },
    TeamRun {
        snapshot: crate::teams::TeamRunSnapshot,
    },
    TeamRuns {
        page: crate::teams::TeamRunPage,
    },
    TeamDecisions {
        page: crate::teams::TeamDecisionPage,
    },
    TeamDecision {
        decision: crate::teams::TeamDecision,
    },
    TeamAudit {
        events: Vec<crate::teams::TeamAuditEvent>,
    },
    ArtifactRetention {
        page: crate::artifact_retention::ArtifactRetentionPage,
    },
    ArtifactCleaned {
        receipt: crate::artifact_retention::ArtifactCleanupReceipt,
    },
    ArtifactLibrary {
        page: crate::artifact_library::ArtifactLibraryPage,
    },
    ArtifactHtmlManifest {
        result: crate::artifact_library::ArtifactHtmlManifest,
    },
    ArtifactHtmlSource {
        result: crate::artifact_library::ArtifactHtmlSource,
    },
    WorkflowHtml {
        #[ts(type = "unknown")]
        result: serde_json::Value,
    },
    ArtifactDocument {
        document: crate::artifact_library::ArtifactDocument,
    },
    ArtifactPdfPage {
        page: crate::artifact_library::ArtifactPdfPage,
    },
    WorkflowPdfPage {
        #[ts(type = "unknown")]
        result: serde_json::Value,
    },
    WorkspaceControl {
        snapshot: crate::control::ControlSnapshot,
    },
    UsageLedger {
        page: crate::usage_ledger::UsageLedgerPage,
    },
    InboxNotifications {
        batch: Option<crate::inbox_notifications::InboxNotificationBatch>,
    },
    InboxHistory {
        page: crate::inbox::InboxPage,
    },
    CommandResourceUsage {
        usage: crate::command_resources::CommandResourceUsage,
    },
    RemoteExecutions {
        page: crate::remote_control::RemoteExecutionPage,
    },
    InboxWrite {
        receipt: crate::gateway_inbox::InboxWriteReceipt,
    },
    Inbox {
        snapshot: crate::inbox::InboxSnapshot,
    },
    AutomationRun {
        run: crate::control::AutomationRun,
    },
    AutomationMissing {
        id: Uuid,
    },
    AutomationRuns {
        page: crate::control::AutomationPage,
    },
    WorkflowInsights {
        insights: crate::workflow_insights::WorkflowInsights,
    },
    RoutineSchedulePreview {
        preview: crate::control::RoutineSchedulePreview,
    },
    WorkflowDraft {
        workflow: crate::control::Workflow,
    },
    Ack,
    SessionRuntime {
        runtime_id: Option<Uuid>,
        supports_steer: bool,
    },
    Started {
        supports_steer: bool,
    },
    OptionsApplied {
        applied: bool,
    },
    Cursor {
        cursor: Option<Value>,
    },
    Settings {
        settings: DaemonSettings,
    },
    ProviderProbe {
        probe: ProviderProbe,
        version: Option<String>,
    },
    PlanUsage {
        usage: Option<PlanUsage>,
    },
    HarnessAccounts {
        accounts: crate::accounts::HarnessAccounts,
    },
    Board {
        board: crate::board::Board,
    },
    ProjectFolder {
        path: PathBuf,
    },
    /// `None` when no other computer could clone the project.
    ProjectOrigin {
        origin: Option<ProjectOrigin>,
    },
    ProjectAssets {
        assets: Vec<crate::assets::ProjectAsset>,
        /// Older files were left out.
        more: bool,
    },
    Kits {
        kits: Vec<crate::kits::KitEntry>,
    },
    WorkflowFiles {
        files: Vec<crate::workflow_files::WorkflowFileEntry>,
    },
    WorkflowOpened {
        workflow: crate::control::Workflow,
        snapshot: crate::control::ControlSnapshot,
    },
    WorkflowExported {
        path: String,
    },
    ModelServers {
        servers: Vec<crate::model_servers::ModelServerStatus>,
    },
    ComputerPermissions {
        permissions: ComputerPermissions,
    },
    Transcript {
        text: String,
    },
    UsageHistory {
        history: UsageHistory,
    },
    SkillsCatalog {
        catalog: SkillsCatalog,
    },
    TaskState {
        projects: Vec<Project>,
        sessions: Vec<AgentSession>,
        default_cwd: PathBuf,
        projectless_root: Option<PathBuf>,
    },
    TaskStateSaved {
        sessions: Vec<AgentSession>,
    },
    Session {
        session: Option<AgentSession>,
    },
    SessionMessageMatches {
        matches: Vec<SessionMessageMatch>,
    },
    TaskSummaries {
        summaries: Vec<crate::persistence::TaskSummary>,
    },
    ProviderSessions {
        sessions: Vec<ProviderSessionSummary>,
    },
    ProviderSessionHistory {
        history: ProviderSessionHistory,
    },
    ComposerDrafts {
        drafts: ComposerDrafts,
    },
    BlobStored {
        reference: String,
        path: PathBuf,
    },
    AttachmentStored {
        attachment: StoredAttachment,
    },
    BlobData {
        #[serde(with = "base64_bytes")]
        #[ts(type = "string")]
        bytes: Vec<u8>,
    },
    ProviderSessionForked {
        result: ProviderSessionFork,
    },
    SessionForked {
        session: AgentSession,
        checkpoint_warning: Option<String>,
    },
    SessionRewound {
        session: AgentSession,
        cleanup_warning: Option<String>,
    },
    Workspace {
        result: WorkspaceResult,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
pub struct RpcError {
    pub message: String,
}

impl From<anyhow::Error> for RpcError {
    fn from(error: anyhow::Error) -> Self {
        Self {
            message: format!("{error:#}"),
        }
    }
}

pub(crate) mod base64_bytes {
    use base64::Engine as _;
    use serde::{Deserialize as _, Deserializer, Serializer};

    pub fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_error_keeps_the_underlying_launch_failure() {
        let error = anyhow::Error::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Working folder is unavailable",
        ))
        .context("failed to start claude in streaming-input mode");
        let wire = RpcError::from(error);
        assert!(wire.message.contains("streaming-input mode"));
        assert!(wire.message.contains("Working folder is unavailable"));
    }

    #[test]
    fn binary_payloads_use_base64_json_strings() {
        let payload = ResponsePayload::BlobData {
            bytes: vec![0, 1, 2, 255],
        };
        let json = serde_json::to_value(&payload).unwrap();

        assert_eq!(json["bytes"], "AAEC/w==");
        let ResponsePayload::BlobData { bytes } = serde_json::from_value(json).unwrap() else {
            panic!("unexpected payload variant");
        };
        assert_eq!(bytes, vec![0, 1, 2, 255]);

        let command = Command::WriteTerminal {
            data: vec![0, 1, 2, 255],
        };
        let json = serde_json::to_value(&command).unwrap();
        assert_eq!(json["type"], "writeTerminal");
        assert_eq!(json["data"], "AAEC/w==");
        let Command::WriteTerminal { data } = serde_json::from_value(json).unwrap() else {
            panic!("unexpected command variant");
        };
        assert_eq!(data, vec![0, 1, 2, 255]);
    }

    #[test]
    fn automation_commands_keep_definition_identity_and_exact_stage_gate() {
        let id = Uuid::new_v4();
        let json = serde_json::to_value(Command::StartAutomation {
            id,
            definition_id: Uuid::new_v4(),
            expected_definition_revision: 7,
        })
        .unwrap();
        assert_eq!(json["type"], "startAutomation");
        assert_eq!(json["expectedDefinitionRevision"], 7);
        assert!(matches!(
            serde_json::from_value::<Command>(json).unwrap(),
            Command::StartAutomation { .. }
        ));
        let json = serde_json::to_value(Command::ResolveAutomationGate {
            id,
            expected_revision: 9,
            stage: 2,
            approved: false,
        })
        .unwrap();
        assert_eq!(json["stage"], 2);
        assert_eq!(json["approved"], false);
        assert!(matches!(
            serde_json::from_value::<Command>(json).unwrap(),
            Command::ResolveAutomationGate {
                stage: 2,
                approved: false,
                ..
            }
        ));
        let legacy: crate::control::WorkflowStage = serde_json::from_str(
            r#"{"title":"Review","instructions":"Review changes","requiresDecision":true}"#,
        )
        .unwrap();
        assert!(legacy.team_id.is_none());
    }
    #[test]
    fn team_commands_have_typed_execution_settings_and_stable_wire_fields() {
        let run_id = Uuid::new_v4();
        let json = serde_json::to_value(Command::PrepareTeamRun {
            run_id,
            expected_definition_revision: 3,
            team_id: Uuid::new_v4(),
            objective: "Deliver report".into(),
            limits: Default::default(),
            access: Default::default(),
        })
        .unwrap();
        assert_eq!(json["type"], "prepareTeamRun");
        assert_eq!(json["runId"], run_id.to_string());
        assert_eq!(json["expectedDefinitionRevision"], 3);
        assert_eq!(json["limits"]["requireChildReview"], true);
        assert_eq!(json["limits"]["maxReworkRounds"], 2);
        assert_eq!(json["limits"]["maxTokens"], 2_000_000);
        assert!(matches!(
            serde_json::from_value::<Command>(json).unwrap(),
            Command::PrepareTeamRun { .. }
        ));
        let queued = serde_json::to_value(Command::QueueTeamTask {
            run_id,
            project_id: Uuid::new_v4(),
            expected_definition_revision: 3,
            team_id: Uuid::new_v4(),
            source_prompt: "@engineering Inspect files".into(),
            attachments: vec![],
        })
        .unwrap();
        assert_eq!(queued["type"], "queueTeamTask");
        assert_eq!(queued["sourcePrompt"], "@engineering Inspect files");
        assert!(matches!(
            serde_json::from_value::<Command>(queued).unwrap(),
            Command::QueueTeamTask { .. }
        ));
        let execution = serde_json::to_value(crate::teams::AgentExecution::default()).unwrap();
        assert_eq!(execution["environment"], "local");
        assert_eq!(execution["localFallback"], true);
        assert_eq!(
            serde_json::to_value(crate::teams::ExecutionEnvironment::NebiusSandbox).unwrap(),
            "nebiusSandbox"
        );
    }

    #[test]
    fn team_decision_commands_bind_the_exact_persisted_revision() {
        let id = Uuid::new_v4();
        let value = serde_json::to_value(Command::ResolveTeamDecision {
            decision_id: id,
            expected_revision: 7,
            approve: false,
        })
        .unwrap();
        assert_eq!(value["type"], "resolveTeamDecision");
        assert_eq!(value["decisionId"], id.to_string());
        assert_eq!(value["expectedRevision"], 7);
        assert_eq!(value["approve"], false);
        assert!(matches!(
            serde_json::from_value::<Command>(value).unwrap(),
            Command::ResolveTeamDecision {
                expected_revision: 7,
                approve: false,
                ..
            }
        ));
        let value = serde_json::to_value(Command::ListTeamDecisions {
            project_id: Some(id),
            pending_only: true,
            after: None,
            limit: 32,
        })
        .unwrap();
        assert_eq!(value["type"], "listTeamDecisions");
        assert_eq!(value["projectId"], id.to_string());
        assert_eq!(value["pendingOnly"], true);
        assert!(matches!(
            serde_json::from_value::<Command>(value).unwrap(),
            Command::ListTeamDecisions {
                pending_only: true,
                limit: 32,
                ..
            }
        ));
    }

    #[test]
    fn team_source_apply_binds_immutable_review_and_revision() {
        let id = Uuid::new_v4();
        let value = serde_json::to_value(Command::ApplyTeamIntegration {
            id,
            expected_revision: 3,
        })
        .unwrap();
        assert_eq!(value["type"], "applyTeamIntegration");
        assert_eq!(value["id"], id.to_string());
        assert_eq!(value["expectedRevision"], 3);
        assert!(matches!(
            serde_json::from_value::<Command>(value).unwrap(),
            Command::ApplyTeamIntegration {
                expected_revision: 3,
                ..
            }
        ));
    }

    #[test]
    fn team_checkpoint_resume_command_binds_assignment_and_run_revision() {
        let run = Uuid::new_v4();
        let work = Uuid::new_v4();
        let value = serde_json::to_value(Command::ResumeTeamAssignment {
            run_id: run,
            assignment_id: work,
            expected_revision: 9,
        })
        .unwrap();
        assert_eq!(value["type"], "resumeTeamAssignment");
        assert_eq!(value["runId"], run.to_string());
        assert_eq!(value["assignmentId"], work.to_string());
        assert_eq!(value["expectedRevision"], 9);
        assert!(matches!(
            serde_json::from_value::<Command>(value).unwrap(),
            Command::ResumeTeamAssignment {
                expected_revision: 9,
                ..
            }
        ));
    }

    #[test]
    fn team_recovery_confirmation_pins_attempt_revision_and_exact_evidence() {
        use crate::teams::TeamRecoveryConfirmation;
        let run = Uuid::new_v4();
        let work = Uuid::new_v4();
        let attempt = Uuid::new_v4();
        let id = Uuid::new_v4();
        for confirmation in [
            TeamRecoveryConfirmation::HostStopped,
            TeamRecoveryConfirmation::BindRemoteOperation {
                request_id: id,
                operation_id: uuid::Uuid::new_v4(),
            },
            TeamRecoveryConfirmation::VerifyRemoteStopped,
            TeamRecoveryConfirmation::FileApplied { id },
            TeamRecoveryConfirmation::FileRestored { id },
            TeamRecoveryConfirmation::AppSucceeded {
                decision_id: id,
                evidence: "Provider item verified".into(),
            },
            TeamRecoveryConfirmation::AppFailed {
                decision_id: id,
                evidence: "Provider rejection verified".into(),
            },
            TeamRecoveryConfirmation::PrepareContinuation,
        ] {
            let value = serde_json::to_value(Command::ConfirmTeamRecovery {
                run_id: run,
                assignment_id: work,
                attempt_id: attempt,
                expected_revision: 7,
                confirmation: confirmation.clone(),
            })
            .unwrap();
            assert_eq!(value["type"], "confirmTeamRecovery");
            assert_eq!(value["attemptId"], attempt.to_string());
            assert_eq!(value["expectedRevision"], 7);
            let Command::ConfirmTeamRecovery {
                confirmation: roundtrip,
                ..
            } = serde_json::from_value(value).unwrap()
            else {
                panic!("Wrong command")
            };
            assert_eq!(confirmation, roundtrip);
        }
        assert!(
            serde_json::from_value::<TeamRecoveryConfirmation>(
                serde_json::json!({"kind":"fileApplied","id":id,"extraApproval":true})
            )
            .is_err()
        );
    }

    #[test]
    fn team_remote_recovery_preserves_command_purpose_and_legacy_default() {
        use crate::teams::{TeamRemotePurpose, TeamRemoteRecovery};
        let legacy = serde_json::json!({"requestId":Uuid::new_v4(),"imageId":Uuid::new_v4(),
            "project":"fixture-project","operationId":null,"state":"submitting","canBind":true});
        let default: TeamRemoteRecovery = serde_json::from_value(legacy.clone()).unwrap();
        assert!(matches!(
            default.purpose,
            TeamRemotePurpose::ModelCompletion
        ));
        let mut command = legacy;
        command["purpose"] = serde_json::json!("command");
        let command: TeamRemoteRecovery = serde_json::from_value(command).unwrap();
        assert!(matches!(command.purpose, TeamRemotePurpose::Command));
        let wire = serde_json::to_value(command).unwrap();
        assert_eq!(wire["purpose"], "command");
        assert_eq!(wire.as_object().unwrap().len(), 7);
        for private in ["argv", "inputs", "outputs", "token", "policy"] {
            assert!(wire.get(private).is_none());
        }
    }

    #[test]
    fn team_followup_command_preserves_run_and_human_message_identity() {
        let message = crate::model::QueuedMessage::new("Include the API evidence");
        let run_id = Uuid::new_v4();
        let wire = serde_json::to_value(Command::QueueTeamFollowUp {
            run_id,
            message: message.clone(),
        })
        .unwrap();
        assert_eq!(wire["type"], "queueTeamFollowUp");
        assert_eq!(wire["runId"], run_id.to_string());
        let Command::QueueTeamFollowUp {
            run_id: decoded,
            message: decoded_message,
        } = serde_json::from_value(wire).unwrap()
        else {
            panic!("command")
        };
        assert_eq!(decoded, run_id);
        assert_eq!(decoded_message.id, message.id);
        assert_eq!(decoded_message.content, message.content);
    }

    #[test]
    fn response_fork_command_uses_stable_camel_case_fields() {
        let json =
            serde_json::to_value(Command::ForkSessionFromResponse { turn_count: 7 }).unwrap();

        assert_eq!(json["type"], "forkSessionFromResponse");
        assert_eq!(json["turnCount"], 7);
        assert!(PROTOCOL_VERSION >= 8);
    }

    #[test]
    fn message_rewind_command_uses_stable_camel_case_fields() {
        let json = serde_json::to_value(Command::RewindSessionToMessage { turn_count: 4 }).unwrap();

        assert_eq!(json["type"], "rewindSessionToMessage");
        assert_eq!(json["turnCount"], 4);
        assert!(PROTOCOL_VERSION >= 8);
    }

    #[test]
    fn provider_session_commands_use_stable_wire_fields() {
        let list = serde_json::to_value(Command::ListProviderSessions {
            provider: ProviderKind::Codex,
            limit: 250,
        })
        .unwrap();
        assert_eq!(list["type"], "listProviderSessions");
        assert_eq!(list["provider"], "codex");
        assert_eq!(list["limit"], 250);

        let load = serde_json::to_value(Command::LoadProviderSession {
            cursor: ProviderResumeCursor::Codex {
                thread_id: "01900000-0000-7000-8000-000000000001".into(),
            },
            cwd: PathBuf::from("/tmp/project"),
            account_id: None,
        })
        .unwrap();
        assert_eq!(load["type"], "loadProviderSession");
        assert_eq!(load["cursor"]["provider"], "codex");
        assert_eq!(
            load["cursor"]["threadId"],
            "01900000-0000-7000-8000-000000000001"
        );
        assert_eq!(load["cwd"], "/tmp/project");
    }

    #[test]
    fn handshake_and_replay_field_names_are_stable() {
        let session_id = Uuid::nil();
        let runtime_id = Uuid::from_u128(1);
        let message = ClientMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
            token: "secret".into(),
            client_id: Uuid::from_u128(2),
            resume_from: vec![ReplayCursor {
                session_id,
                runtime_id,
                epoch: Uuid::from_u128(3),
                sequence: 9,
            }],
        };
        let json = serde_json::to_value(message).unwrap();

        assert_eq!(json["type"], "hello");
        assert_eq!(json["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(json["resumeFrom"][0]["sessionId"], session_id.to_string());
        assert_eq!(json["resumeFrom"][0]["runtimeId"], runtime_id.to_string());
        assert_eq!(
            json["resumeFrom"][0]["epoch"],
            Uuid::from_u128(3).to_string()
        );
        assert!(json.get("protocol_version").is_none());
    }

    #[test]
    fn composer_draft_changes_have_stable_wire_keys() {
        let project_id = Uuid::from_u128(7);
        let command = Command::ApplyComposerDraftChanges {
            changes: vec![ComposerDraftChange {
                target: crate::persistence::ComposerDraftTarget::NewSession { project_id },
                draft: Some(crate::persistence::ComposerDraft {
                    text: "unfinished".into(),
                    attachments: Vec::new(),
                }),
            }],
        };
        let json = serde_json::to_value(command).unwrap();

        assert_eq!(json["type"], "applyComposerDraftChanges");
        assert_eq!(json["changes"][0]["target"]["type"], "newSession");
        assert_eq!(
            json["changes"][0]["target"]["projectId"],
            project_id.to_string()
        );
        assert_eq!(json["changes"][0]["draft"]["text"], "unfinished");
    }
}
