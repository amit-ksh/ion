//! Native workspace navigation and definition editor. All RPC, credential,
//! model and document work runs on workers; render reads in-memory snapshots.
use super::*;
use gpui::{KeyBinding, actions};

actions!(waku_workspace_control, [DismissControlEditor]);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(
            "escape",
            DismissControlEditor,
            Some("WorkspaceControlEditor"),
        ),
        KeyBinding::new(
            "escape",
            DismissControlEditor,
            Some("WorkspaceControlEditor > TextInput"),
        ),
    ]);
}
use waku_client::control::*;
use waku_client::teams::{
    AgentAccess, AgentExecution, AssignmentStatus, ExecutionEnvironment, TeamRunSnapshot,
    TeamRunStatus, TeamRunSummary,
};
pub(super) mod app_icons;
mod artifacts_ui;
mod automation_ui;
pub(super) mod board_ui;
mod definition_ui;
mod document_preview;
mod hosting_ui;
mod inbox;
mod org_canvas;
mod remote_ui;
mod resource_ui;
mod roster_ui;
mod routine_ui;
mod starter_ui;
mod team_activity;
mod team_apps;
mod team_graph;
mod team_graph_layout;
mod team_hierarchy;
mod team_integration;
mod team_limits;
mod team_recovery;
mod usage_ui;
mod workflow_ui;
use waku_client::{Command as Rpc, ResponsePayload};

fn app_name(slug: &str) -> String {
    match slug {
        "gmail" => "Gmail",
        "github" => "GitHub",
        "googledrive" | "google_drive" => "Google Drive",
        "outlook" => "Outlook",
        "slack" => "Slack",
        "notion" => "Notion",
        "linear" => "Linear",
        "supabase" => "Supabase",
        _ => return slug.replace('_', " "),
    }
    .into()
}
fn account_is_active(this: &Waku, config: &str) -> bool {
    this.control_ui
        .app_configs
        .iter()
        .find(|a| a.id == config)
        .is_some_and(|config| {
            this.control_ui
                .app_accounts
                .iter()
                .any(|a| a.toolkit == config.toolkit && a.status == "ACTIVE")
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum Page {
    Board,
    Dashboard,
    Inbox,
    Decisions,
    Tasks,
    Projects,
    Teams,
    Routines,
    Workflows,
    Artifacts,
    Apps,
    Harnesses,
}
impl Page {
    pub fn label(self) -> &'static str {
        match self {
            Self::Board => "Board",
            Self::Dashboard => "Dashboard",
            Self::Inbox => "Inbox",
            Self::Decisions => "Decisions",
            Self::Tasks => "Tasks",
            Self::Projects => "Projects",
            Self::Teams => "Teams",
            Self::Routines => "Routines",
            Self::Workflows => "Workflows",
            Self::Artifacts => "Artifacts",
            Self::Apps => "Apps",
            Self::Harnesses => "Harnesses",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Board => "icons/list.svg",
            Self::Dashboard => "icons/gauge.svg",
            Self::Inbox => "icons/queue.svg",
            Self::Decisions => "icons/check.svg",
            Self::Tasks => "icons/list.svg",
            Self::Projects => "icons/folder.svg",
            Self::Teams => "icons/fork.svg",
            Self::Routines => "icons/rotate-cw.svg",
            Self::Workflows => "icons/git-branch.svg",
            Self::Artifacts => "icons/file.svg",
            Self::Apps => "icons/package.svg",
            Self::Harnesses => "icons/bot.svg",
        }
    }
}
/// Visual weight of a workspace action. See `control_button_tone`.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ControlTone {
    Primary,
    Secondary,
    Ghost,
}

/// An on/off setting in a form: the switch, then what it controls.
fn toggle_row(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    theme: Theme,
    cx: &mut Context<Waku>,
    action: impl Fn(&mut Waku, &mut Window, &mut Context<Waku>) + 'static,
) -> Div {
    div()
        .min_h(px(32.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(crate::ui::toggle_switch(id, on, false, theme, cx, action))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(sp(12.5))
                .child(label.into()),
        )
}

#[derive(Clone, Copy, PartialEq)]
enum FormKind {
    Agent,
    Team,
    Workflow,
    Routine,
}
pub(super) struct ControlUi {
    artifacts: artifacts_ui::ArtifactsUi,
    hosting: hosting_ui::HostingUi,
    remote: remote_ui::RemoteUi,
    resources: resource_ui::ResourceUi,
    preview: document_preview::DocumentPreview,
    pub page: Option<Page>,
    pub snapshot: ControlSnapshot,
    pub(super) snapshot_loaded: bool,
    pub(super) team_index: Rc<Vec<Team>>,
    pub(super) team_names: HashSet<String>,
    pub(super) duplicate_team_names: HashSet<String>,
    pub busy: bool,
    /// The in-flight request is a workflow draft, not a save.
    generating: bool,
    inbox: inbox::InboxUi,
    usage: usage_ui::UsageUi,
    generation: u64,
    editor_generation: u64,
    error: Option<String>,
    form: Option<FormKind>,
    edit_id: Option<Uuid>,
    name: Entity<TextInput>,
    instructions: Entity<TextInput>,
    expertise: Entity<TextInput>,
    model: Entity<TextInput>,
    interval: Entity<TextInput>,
    routine: routine_ui::RoutineUi,
    pub(super) board: board_ui::BoardUi,
    provider: ProviderKind,
    account: Option<Uuid>,
    execution: AgentExecution,
    access: AgentAccess,
    expected_output: Entity<TextInput>,
    concurrency: Entity<TextInput>,
    sandbox_target: Entity<TextInput>,
    project: Option<Uuid>,
    members: Vec<TeamMember>,
    team_graph: Rc<team_graph::Graph>,
    team_graph_selected: Option<Uuid>,
    /// Teams page shows the definitions as a list instead of the org chart.
    team_list: bool,
    org: org_canvas::View,
    /// A subagent being created from the org chart, attached once it saves.
    pending_report: Option<org_canvas::PendingReport>,
    /// Company logos for apps without a bundled mark, keyed by toolkit.
    app_logos: RefCell<HashMap<String, app_icons::AppLogo>>,
    limit_inputs: Vec<(team_limits::LimitField, Entity<TextInput>)>,
    child_review: bool,
    stages: Vec<(
        Entity<TextInput>,
        Entity<TextInput>,
        bool,
        Option<Uuid>,
        Vec<String>,
        workflow_ui::TransitionUi,
        Option<WorkflowRetryPolicy>,
        bool,
        workflow_ui::ActionUi,
    )>,
    pending_stages: Option<Vec<WorkflowStage>>,
    routine_team: Option<Uuid>,
    routine_workflow: Option<Uuid>,
    automation_runs: Rc<Vec<AutomationRun>>,
    automation_detail: Option<Rc<AutomationRun>>,
    automation_selected: Option<Uuid>,
    automation_definition: Option<Uuid>,
    automation_history: bool,
    /// Show the starter templates even when the page already has records.
    show_templates: bool,
    automation_after: Option<Uuid>,
    automation_cursor: Option<Uuid>,
    automation_previous: Vec<Option<Uuid>>,
    automation_pending: u32,
    automation_requests: HashMap<Uuid, (Uuid, u64)>,
    focus: FocusHandle,
    rows_key: u64,
    list: ListState,
    scrollbar: Rc<ScrollbarState>,
    rows: Rc<Vec<Row>>,
    filter_project: Option<Uuid>,
    filter_task: Option<Uuid>,
    filter_kind: NoticeKind,
    filter_status: NoticeStatus,
    accepted_proposal: Option<WorkspaceAction>,
    app_configs: Vec<crate::credentials::ComposioAuthConfig>,
    app_accounts: Vec<crate::credentials::GatewayAccount>,
    pub(super) mention_apps: Rc<Vec<waku_client::composer_complete::ComposerApp>>,
    pub(super) mention_apps_busy: bool,
    pub(super) mention_apps_error: bool,
    pub(super) mention_apps_generation: u64,
    apps_busy: bool,
    apps_generation: u64,
    apps_workspace: Option<String>,
    apps_next: Option<String>,
    apps_after: Option<String>,
    apps_previous: Vec<Option<String>>,
    pub(super) app_search: Entity<TextInput>,
    apps_connected_only: bool,
    app_action_account: Option<String>,
    app_action_search: Entity<TextInput>,
    app_action_tools: Vec<crate::credentials::composio::ComposioTool>,
    app_action_next: Option<String>,
    app_action_busy: bool,
    app_action_generation: u64,
    team_decisions: Rc<Vec<waku_client::teams::TeamDecision>>,
    decisions_after: Option<Uuid>,
    decisions_cursor: Option<Uuid>,
    decisions_previous: Vec<Option<Uuid>>,
    pending_team_decisions: u32,
    team_runs: Rc<Vec<TeamRunSummary>>,
    team_run: Option<Rc<TeamRunSnapshot>>,
    recovery: team_recovery::RecoveryUi,
    recovery_evidence: Entity<TextInput>,
    recovery_operation: Entity<TextInput>,
    integration: Option<std::sync::Arc<waku_client::teams::TeamIntegration>>,
    integration_busy: bool,
    integration_generation: u64,
    integration_error: Option<String>,
    integration_expanded: HashSet<usize>,
    integration_rows: Rc<Vec<std::sync::Arc<team_integration::SourceChangeRow>>>,
    selected_run: Option<Uuid>,
    runs_tab: bool,
    runs_team: Option<Uuid>,
    runs_cursor: Option<Uuid>,
    runs_after: Option<Uuid>,
    runs_previous: Vec<Option<Uuid>>,
    activity_busy: bool,
    activity_loaded: bool,
    activity_generation: u64,
    activity_revision: u64,
    activity_polling: bool,
    activity_open_generation: u64,
    activity_error: Option<String>,
}
#[derive(Clone)]
enum Row {
    Inbox(Rc<inbox::InboxRow>),
    InboxEvent(Rc<waku_client::inbox::InboxEntry>),
    Task(Uuid),
    Project(Uuid),
    Record(ControlRecord),
    /// A labelled group heading with its item count.
    Section(&'static str, usize),
    /// One agent in the Teams page roster.
    Roster(Rc<RosterRow>),
    TeamGraph(Rc<team_graph::Graph>),
    TeamRun(Rc<TeamRunSummary>),
    Assignment(Rc<team_activity::AssignmentRow>),
    TeamFollowUp(Rc<waku_client::teams::TeamFollowUp>),
    RecoveryFile(usize, std::sync::Arc<team_recovery::FileRow>),
    RecoveryApp(std::sync::Arc<team_recovery::AppRow>),
    RecoveryRemote(std::sync::Arc<team_recovery::RemoteRow>),
    SourceChange(usize, std::sync::Arc<team_integration::SourceChangeRow>),
    SourceDiffLine(usize, std::sync::Arc<crate::review_diff::Line>),
    SourceConflict(String),
    TeamDecision(Rc<waku_client::teams::TeamDecision>),
    Account(String, String, String),
    Empty(&'static str),
    Notice(Notice),
    AppPair(Vec<crate::credentials::ComposioAuthConfig>, usize),
    Automation(Rc<AutomationRun>),
    AutomationStage(Rc<AutomationRun>, usize),
}
struct RosterRow {
    agent: AgentProfile,
    /// Each team the agent belongs to, and whether it leads that team.
    teams: Vec<(String, bool)>,
    /// Ends of the roster, which carry the group's rounded corners.
    first: bool,
    last: bool,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
enum NoticeKind {
    #[default]
    All,
    Proposal,
    Approval,
    Question,
    Issue,
    Completed,
    Artifact,
    Decision,
}
impl NoticeKind {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All types",
            Self::Proposal => "Proposed tasks",
            Self::Approval => "Approvals",
            Self::Question => "Questions",
            Self::Issue => "Issues",
            Self::Completed => "Completed work",
            Self::Artifact => "Documents",
            Self::Decision => "Decisions",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
enum NoticeStatus {
    #[default]
    All,
    Pending,
    Resolved,
}
impl NoticeStatus {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All statuses",
            Self::Pending => "Needs action",
            Self::Resolved => "Resolved",
        }
    }
}
#[derive(Clone)]
struct Notice {
    project: Option<Uuid>,
    task: Option<Uuid>,
    title: String,
    detail: String,
    kind: NoticeKind,
    pending: bool,
    timestamp: u64,
    record: Option<ControlRecord>,
    run: Option<Uuid>,
    decision: Option<Rc<waku_client::teams::TeamDecision>>,
}
impl ControlUi {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            artifacts: artifacts_ui::ArtifactsUi::new(window, cx),
            hosting: hosting_ui::HostingUi::new(window, cx),
            remote: remote_ui::RemoteUi::new(cx),
            resources: resource_ui::ResourceUi::new(cx),
            preview: document_preview::DocumentPreview::new(cx),
            page: None,
            snapshot: ControlSnapshot::default(),
            snapshot_loaded: false,
            team_index: Rc::new(Vec::new()),
            team_names: HashSet::new(),
            duplicate_team_names: HashSet::new(),
            busy: false,
            generating: false,
            inbox: inbox::InboxUi::default(),
            usage: usage_ui::UsageUi::new(window, cx),
            generation: 0,
            editor_generation: 0,
            error: None,
            form: None,
            edit_id: None,
            name: cx.new(|cx| TextInput::new(window, cx).placeholder("A short, recognisable name")),
            instructions: cx.new(|cx| {
                TextInput::new(window, cx)
                    .multi_line()
                    .auto_height_up_to(px(100.0))
                    .placeholder("What it should do, and what done looks like")
            }),
            expertise: cx
                .new(|cx| TextInput::new(window, cx).placeholder("e.g. API design, test coverage")),
            model: cx.new(|cx| TextInput::new(window, cx).placeholder("Use harness default")),
            interval: cx.new(|cx| TextInput::new(window, cx).placeholder("Interval in minutes")),
            routine: routine_ui::RoutineUi::new(window, cx),
            board: board_ui::BoardUi::new(window, cx),
            provider: ProviderKind::default(),
            account: None,
            execution: AgentExecution::default(),
            access: AgentAccess::default(),
            expected_output: cx.new(|cx| {
                TextInput::new(window, cx).placeholder("Document, patch and validation evidence")
            }),
            concurrency: cx.new(|cx| TextInput::new(window, cx).placeholder("1")),
            sandbox_target: cx
                .new(|cx| TextInput::new(window, cx).placeholder("Configured sandbox target")),
            project: None,
            members: Vec::new(),
            team_graph: Rc::new(team_graph::Graph::default()),
            team_graph_selected: None,
            team_list: false,
            org: org_canvas::View::default(),
            pending_report: None,
            app_logos: RefCell::default(),
            limit_inputs: team_limits::inputs(window, cx),
            child_review: true,
            stages: Vec::new(),
            pending_stages: None,
            routine_team: None,
            routine_workflow: None,
            automation_runs: Rc::new(Vec::new()),
            automation_detail: None,
            automation_selected: None,
            automation_definition: None,
            automation_history: false,
            show_templates: false,
            automation_after: None,
            automation_cursor: None,
            automation_previous: Vec::new(),
            automation_pending: 0,
            automation_requests: HashMap::new(),
            focus: cx.focus_handle(),
            rows_key: 0,
            list: ListState::new(0, ListAlignment::Top, px(72.0)),
            scrollbar: ScrollbarState::new(),
            rows: Rc::new(Vec::new()),
            filter_project: None,
            filter_task: None,
            filter_kind: NoticeKind::All,
            filter_status: NoticeStatus::All,
            accepted_proposal: None,
            app_configs: Vec::new(),
            app_accounts: Vec::new(),
            mention_apps: Rc::new(Vec::new()),
            mention_apps_busy: false,
            mention_apps_error: false,
            mention_apps_generation: 0,
            apps_busy: false,
            apps_generation: 0,
            apps_workspace: None,
            apps_next: None,
            apps_after: None,
            apps_previous: Vec::new(),
            app_search: cx.new(|cx| TextInput::new(window, cx).placeholder("Search apps")),
            apps_connected_only: false,
            app_action_account: None,
            app_action_search: cx
                .new(|cx| TextInput::new(window, cx).placeholder("Search actions")),
            app_action_tools: Vec::new(),
            app_action_next: None,
            app_action_busy: false,
            app_action_generation: 0,
            team_decisions: Rc::new(Vec::new()),
            decisions_after: None,
            decisions_cursor: None,
            decisions_previous: Vec::new(),
            pending_team_decisions: 0,
            team_runs: Rc::new(Vec::new()),
            team_run: None,
            recovery: Default::default(),
            recovery_operation: cx
                .new(|cx| TextInput::new(window, cx).placeholder("Sandbox operation UUID")),
            recovery_evidence: cx.new(|cx| {
                TextInput::new(window, cx).placeholder("Provider record or outcome evidence")
            }),
            integration: None,
            integration_busy: false,
            integration_generation: 0,
            integration_error: None,
            integration_expanded: HashSet::new(),
            integration_rows: Rc::new(vec![]),
            selected_run: None,
            runs_tab: false,
            runs_team: None,
            runs_cursor: None,
            runs_after: None,
            runs_previous: Vec::new(),
            activity_busy: false,
            activity_loaded: false,
            activity_generation: 0,
            activity_revision: 0,
            activity_polling: false,
            activity_open_generation: 0,
            activity_error: None,
        }
    }
}
impl Waku {
    pub(super) fn invalidate_composio_apps(&mut self) {
        self.control_ui.apps_generation = self.control_ui.apps_generation.wrapping_add(1);
        self.control_ui.apps_busy = false;
        self.control_ui.mention_apps_generation =
            self.control_ui.mention_apps_generation.wrapping_add(1);
        self.control_ui.mention_apps_busy = false;
        self.control_ui.mention_apps_error = false;
        self.control_ui.apps_workspace = None;
        self.control_ui.apps_next = None;
        self.control_ui.apps_after = None;
        self.control_ui.apps_previous.clear();
        self.control_ui.app_action_generation =
            self.control_ui.app_action_generation.wrapping_add(1);
        self.control_ui.app_action_busy = false;
        self.control_ui.app_action_tools.clear();
        self.control_ui.app_action_account = None;
        self.control_ui.app_configs.clear();
        self.control_ui.app_accounts.clear();
        self.control_ui.mention_apps = Rc::new(Vec::new());
    }
    fn refresh_composio_apps(&mut self, cx: &mut Context<Self>) {
        self.load_composio_apps(None, cx);
    }
    fn load_composio_apps(&mut self, cursor: Option<String>, cx: &mut Context<Self>) {
        if self.control_ui.apps_busy {
            return;
        }
        self.control_ui.apps_busy = true;
        self.control_ui.apps_generation = self.control_ui.apps_generation.wrapping_add(1);
        let generation = self.control_ui.apps_generation;
        let expected = self.cloud_ui.status.workspace_id.clone();
        let query = self
            .control_ui
            .app_search
            .read(cx)
            .content()
            .trim()
            .to_owned();
        let connected = self.control_ui.apps_connected_only;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || {
                        crate::credentials::CredentialService::global().composio_app_page(
                            &query,
                            cursor.as_deref(),
                            connected,
                            expected.as_deref(),
                        )
                    })
                    .await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.control_ui.apps_generation != generation {
                    return;
                }
                this.control_ui.apps_busy = false;
                match result {
                    Ok(page) => {
                        this.control_ui.apps_workspace = page.workspace_id;
                        this.control_ui.apps_next = page.next_cursor;
                        this.control_ui.app_configs = page.apps;
                        this.control_ui.app_accounts = page.accounts;
                        this.control_ui.error = None;
                        this.refresh_composer_reference_apps(cx);
                    }
                    Err(error) => {
                        this.control_ui.app_configs.clear();
                        this.control_ui.app_accounts.clear();
                        this.control_ui.apps_workspace = None;
                        this.control_ui.apps_next = None;
                        this.control_ui.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn connect_composio_app(&mut self, config_id: String, cx: &mut Context<Self>) {
        if config_id.starts_with("available:") || config_id.starts_with("unavailable:") {
            return;
        }
        if config_id.starts_with("configure:") {
            cx.open_url("https://dashboard.composio.dev");
            return;
        }
        if self.control_ui.apps_busy {
            return;
        }
        self.control_ui.apps_busy = true;
        self.control_ui.apps_generation += 1;
        let generation = self.control_ui.apps_generation;
        let expected_workspace = self.control_ui.apps_workspace.clone();
        // Legacy personal projects retain their stable per-install identity.
        let user_id = self.state.composio_user_id();
        self.save();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || {
                        crate::credentials::CredentialService::global().composio_connect_for(
                            &config_id,
                            &user_id,
                            expected_workspace.as_deref(),
                        )
                    })
                    .await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.control_ui.apps_generation != generation {
                    return;
                }
                this.control_ui.apps_busy = false;
                match result {
                    Ok(url) => {
                        cx.open_url(&url);
                        this.show_toast("Complete app sign-in, then refresh Apps.");
                    }
                    Err(error) => this.control_ui.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn disconnect_composio_app(&mut self, account_id: String, cx: &mut Context<Self>) {
        if self.control_ui.apps_busy {
            return;
        }
        self.control_ui.apps_busy = true;
        self.control_ui.apps_generation = self.control_ui.apps_generation.wrapping_add(1);
        let generation = self.control_ui.apps_generation;
        let expected = self.control_ui.apps_workspace.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || {
                        crate::credentials::CredentialService::global()
                            .composio_disconnect(&account_id, expected.as_deref())
                    })
                    .await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.control_ui.apps_generation != generation {
                    return;
                }
                this.control_ui.apps_busy = false;
                match result {
                    Ok(()) => {
                        this.invalidate_composio_apps();
                        this.refresh_composio_apps(cx);
                        this.show_toast("App disconnected.");
                    }
                    Err(error) => this.control_ui.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn workspace_notices(&self) -> Vec<Notice> {
        let mut notices = Vec::new();
        for session in self
            .state
            .sessions
            .iter()
            .filter(|s| s.has_started() && s.team_assignment.is_none())
        {
            let runtime = self.runtimes.get(&session.id);
            let mut add = |kind, pending, title: String, detail: String| {
                notices.push(Notice {
                    project: Some(session.project_id),
                    task: Some(session.id),
                    title,
                    detail,
                    kind,
                    pending,
                    timestamp: session.updated_at,
                    record: None,
                    run: None,
                    decision: None,
                })
            };
            if let Some(permission) = runtime.and_then(|r| r.pending_permission.as_ref()) {
                add(
                    if permission.title.starts_with("Decision: ") {
                        NoticeKind::Decision
                    } else {
                        NoticeKind::Approval
                    },
                    true,
                    permission.title.clone(),
                    permission.detail.clone(),
                );
            }
            if let Some(input) = runtime.and_then(|r| r.pending_user_input.as_ref()) {
                let question = input
                    .current_question()
                    .map(|q| q.question.clone())
                    .unwrap_or_else(|| "Agent needs your answer".into());
                add(
                    NoticeKind::Question,
                    true,
                    question,
                    session.display_title().into(),
                );
            }
            if runtime.is_some_and(|r| r.pending_computer_approval.is_some()) {
                add(
                    NoticeKind::Approval,
                    true,
                    "Computer action needs approval".into(),
                    session.display_title().into(),
                );
            }
            if session.status == SessionStatus::Waiting
                && runtime.is_none_or(|r| {
                    r.pending_permission.is_none()
                        && r.pending_user_input.is_none()
                        && r.pending_computer_approval.is_none()
                })
            {
                add(
                    NoticeKind::Decision,
                    true,
                    "Agent needs your decision".into(),
                    session.display_title().into(),
                );
            }
            if session.status == SessionStatus::Failed {
                add(
                    NoticeKind::Issue,
                    true,
                    "Task needs attention".into(),
                    runtime
                        .and_then(|r| r.last_driver_error.clone())
                        .unwrap_or_else(|| session.display_title().into()),
                );
            } else if session.status == SessionStatus::Idle && session.last_reply_at.is_some() {
                let completed = session
                    .turns
                    .last()
                    .is_some_and(|t| t.status == TurnStatus::Completed);
                add(
                    NoticeKind::Completed,
                    false,
                    if completed {
                        "Task completed"
                    } else {
                        "Task updated"
                    }
                    .into(),
                    session.display_title().into(),
                );
            }
        }
        notices.extend(self.team_activity_notices());
        for record in &self.control_ui.snapshot.records {
            match record {
                ControlRecord::Action(action) => notices.push(Notice {
                    project: Some(action.project_id),
                    task: Some(action.task_id),
                    title: action.title.clone(),
                    detail: action.detail.clone(),
                    kind: if action.action_kind == WorkspaceActionKind::ProposedTask {
                        NoticeKind::Proposal
                    } else {
                        NoticeKind::Decision
                    },
                    pending: action.status == WorkspaceActionStatus::Pending,
                    timestamp: action.created_at,
                    record: Some(record.clone()),
                    run: None,
                    decision: None,
                }),
                ControlRecord::Artifact(artifact) => notices.push(Notice {
                    project: artifact.project_id,
                    task: artifact.task_id,
                    title: artifact.name.clone(),
                    detail: format!(
                        "{} document created by agent",
                        artifact.format.to_uppercase()
                    ),
                    kind: NoticeKind::Artifact,
                    pending: false,
                    timestamp: artifact.created_at,
                    record: Some(record.clone()),
                    run: None,
                    decision: None,
                }),
                _ => {}
            }
        }
        notices.sort_by_key(|n| std::cmp::Reverse(n.timestamp));
        notices
    }
    fn resolve_workspace_action(
        &mut self,
        mut action: WorkspaceAction,
        accept: bool,
        cx: &mut Context<Self>,
    ) {
        if self.control_ui.busy || action.status != WorkspaceActionStatus::Pending {
            return;
        }
        if accept
            && !self
                .state
                .projects
                .iter()
                .any(|p| p.id == action.project_id)
        {
            self.control_ui.error = Some(
                "The proposal's project was removed. Restore the project before accepting.".into(),
            );
            cx.notify();
            return;
        }
        action.status = if accept {
            WorkspaceActionStatus::Accepted
        } else {
            WorkspaceActionStatus::Declined
        };
        if accept && action.action_kind == WorkspaceActionKind::ProposedTask {
            self.control_ui.accepted_proposal = Some(action.clone());
        }
        self.control_request(
            Rpc::SaveWorkspaceRecord {
                expected_revision: self.control_ui.snapshot.revision,
                record: ControlRecord::Action(action),
            },
            cx,
        );
    }
    fn render_workspace_filters(&self, cx: &mut Context<Self>) -> Div {
        #[derive(Clone, Copy)]
        enum Filter {
            Project(Option<Uuid>),
            Task(Option<Uuid>),
            Kind(NoticeKind),
            Status(NoticeStatus),
        }
        let labels = [
            self.control_ui
                .filter_project
                .and_then(|id| self.state.projects.iter().find(|p| p.id == id))
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "All projects".into()),
            self.control_ui
                .filter_task
                .and_then(|id| self.state.sessions.iter().find(|s| s.id == id))
                .map(|s| s.display_title().to_owned())
                .unwrap_or_else(|| "All tasks".into()),
            self.control_ui.filter_kind.label().into(),
            self.control_ui.filter_status.label().into(),
        ];
        let mut bar = div().flex().flex_wrap().gap(px(8.0));
        let count = if self.control_ui.page == Some(Page::Inbox) {
            4
        } else {
            3
        };
        for (index, label) in labels.into_iter().take(count).enumerate() {
            let weak = cx.entity().downgrade();
            let id = format!("workspace-filter-{index}");
            let menu = self.menu_handle(&id, cx);
            bar = bar.child(dropdown_menu(
                self.control_button(id.clone(), label, cx, |_, _, _| {})
                    .child(icon(
                        "icons/chevron-down.svg",
                        12.0,
                        Theme::current(cx).text_secondary,
                    )),
                SharedString::from(id),
                &menu,
                MenuAlign::BelowLeft,
                move |cx| {
                    // Build large project/task option lists only when the menu opens.
                    let Some(entity) = weak.upgrade() else {
                        return Vec::new();
                    };
                    let this = entity.read(cx);
                    let project = this.control_ui.filter_project;
                    let task = this.control_ui.filter_task;
                    let mut options = Vec::new();
                    match index {
                        0 => {
                            options.push((
                                "All projects".to_owned(),
                                Filter::Project(None),
                                project.is_none(),
                            ));
                            options.extend(this.state.projects.iter().map(|p| {
                                (
                                    p.name.clone(),
                                    Filter::Project(Some(p.id)),
                                    project == Some(p.id),
                                )
                            }));
                        }
                        1 => {
                            options.push((
                                "All tasks".to_owned(),
                                Filter::Task(None),
                                task.is_none(),
                            ));
                            options.extend(
                                this.state
                                    .sessions
                                    .iter()
                                    .filter(|s| project.is_none_or(|p| p == s.project_id))
                                    .map(|s| {
                                        (
                                            s.display_title().to_owned(),
                                            Filter::Task(Some(s.id)),
                                            task == Some(s.id),
                                        )
                                    }),
                            );
                        }
                        2 => options.extend(
                            [
                                NoticeKind::All,
                                NoticeKind::Proposal,
                                NoticeKind::Approval,
                                NoticeKind::Question,
                                NoticeKind::Decision,
                                NoticeKind::Issue,
                                NoticeKind::Completed,
                                NoticeKind::Artifact,
                            ]
                            .into_iter()
                            .map(|kind| {
                                (
                                    kind.label().into(),
                                    Filter::Kind(kind),
                                    kind == this.control_ui.filter_kind,
                                )
                            }),
                        ),
                        _ => options.extend(
                            [
                                NoticeStatus::All,
                                NoticeStatus::Pending,
                                NoticeStatus::Resolved,
                            ]
                            .into_iter()
                            .map(|status| {
                                (
                                    status.label().into(),
                                    Filter::Status(status),
                                    status == this.control_ui.filter_status,
                                )
                            }),
                        ),
                    }
                    options
                        .into_iter()
                        .map(|(name, filter, selected)| {
                            let weak = weak.clone();
                            MenuItem::new(name, move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    match filter {
                                        Filter::Project(id) => {
                                            this.control_ui.filter_project = id;
                                            this.control_ui.filter_task = None;
                                            this.control_ui.runs_after = None;
                                            this.control_ui.runs_previous.clear();
                                            this.control_ui.decisions_after = None;
                                            this.control_ui.decisions_previous.clear();
                                            this.control_ui.automation_after = None;
                                            this.control_ui.automation_previous.clear();
                                            this.refresh_team_activity(true, cx);
                                        }
                                        Filter::Task(id) => this.control_ui.filter_task = id,
                                        Filter::Kind(kind) => this.control_ui.filter_kind = kind,
                                        Filter::Status(status) => {
                                            this.control_ui.filter_status = status;
                                            this.control_ui.decisions_after = None;
                                            this.control_ui.decisions_previous.clear();
                                            this.control_ui.automation_after = None;
                                            this.control_ui.automation_previous.clear();
                                            this.refresh_team_activity(true, cx);
                                        }
                                    }
                                    if this.control_ui.page == Some(Page::Inbox) {
                                        this.reset_inbox_history(cx);
                                    }
                                    cx.notify();
                                });
                            })
                            .selected(selected)
                        })
                        .collect()
                },
            ));
        }
        bar
    }
    fn export_control_artifact(&mut self, record: ControlRecord, cx: &mut Context<Self>) {
        let ControlRecord::Artifact(artifact) = record else {
            return;
        };
        let receiver = cx.prompt_for_new_path(&PathBuf::from("."), Some(&artifact.name));
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = receiver.await else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || -> anyhow::Result<()> {
                        let ResponsePayload::BlobData { bytes } = client.request(
                            Uuid::nil(),
                            Uuid::nil(),
                            Rpc::ReadWorkspaceArtifact { id: artifact.id },
                        )?
                        else {
                            anyhow::bail!("Could not read document")
                        };
                        std::fs::write(path, bytes)?;
                        Ok(())
                    })
                    .await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.show_toast("Document saved"),
                    Err(error) => this.control_ui.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn control_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let id = id.into();
        let tone = if matches!(
            id.as_ref(),
            "workspace-create" | "workspace-open-project" | "save-control-definition"
        ) {
            ControlTone::Primary
        } else {
            ControlTone::Secondary
        };
        self.control_button_tone(id, label, tone, cx, action)
    }
    /// A workspace action in one of three weights: the page's single lime
    /// fire action, a quiet pill for ordinary actions, and a borderless ghost
    /// for low-frequency row actions so a card never reads as a wall of boxes.
    pub(super) fn control_button_tone(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        tone: ControlTone,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.control_button_with(id, None, label, tone, cx, action)
    }
    /// A toned workspace action led by an icon in the label color.
    pub(super) fn control_button_icon(
        &self,
        id: impl Into<SharedString>,
        icon_path: &'static str,
        label: impl Into<SharedString>,
        tone: ControlTone,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.control_button_with(id, Some(icon_path), label, tone, cx, action)
    }
    fn control_button_with(
        &self,
        id: impl Into<SharedString>,
        leading: Option<&'static str>,
        label: impl Into<SharedString>,
        tone: ControlTone,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let theme = if self.control_ui.page.is_some() && self.settings_page.is_none() {
            Theme::workspace(cx)
        } else {
            Theme::current(cx)
        };
        let action = Rc::new(action);
        let click = action.clone();
        let primary_hover = Hsla {
            l: theme.primary.l - 0.05,
            ..theme.primary
        };
        let primary_active = Hsla {
            l: theme.primary.l - 0.09,
            ..theme.primary
        };
        let leading_color = match tone {
            ControlTone::Primary => theme.on_primary,
            ControlTone::Secondary => theme.text,
            ControlTone::Ghost => theme.text_secondary,
        };
        let label: SharedString = label.into();
        div()
            .id(id.into())
            .tab_index(0)
            .tab_stop(true)
            .h(px(32.0))
            .flex_shrink_0()
            .px(px(14.0))
            .rounded_full()
            .border_1()
            .flex()
            .items_center()
            .gap(px(7.0))
            .text_size(sp(13.0))
            .font_weight(FontWeight::MEDIUM)
            .cursor_default()
            .map(|button| match tone {
                ControlTone::Primary => button
                    .bg(theme.primary)
                    .border_color(theme.primary)
                    .text_color(theme.on_primary)
                    .font_weight(FontWeight::SEMIBOLD)
                    .shadow(crate::ui::elevation(&theme, crate::ui::Elevation::Rest))
                    .hover(move |style| style.bg(primary_hover).border_color(primary_hover))
                    .active(move |style| style.bg(primary_active).border_color(primary_active)),
                ControlTone::Secondary => button
                    .bg(theme.raised)
                    .border_color(theme.border_strong)
                    .text_color(theme.text)
                    .hover(move |style| style.bg(theme.overlay_strong))
                    .active(move |style| style.bg(theme.overlay)),
                ControlTone::Ghost => button
                    .border_color(gpui::transparent_black())
                    .text_color(theme.text_secondary)
                    .hover(move |style| style.bg(theme.overlay).text_color(theme.text))
                    .active(move |style| style.bg(theme.overlay_strong)),
            })
            .focus_visible(|style| style.border_1().border_color(theme.accent))
            .when_some(leading, |button, path| {
                button.child(icon(path, 14.0, leading_color))
            })
            // An icon-only button has no label; an empty child would add the gap
            // and push the icon off-centre.
            .when(!label.is_empty(), |button| button.child(label))
            .on_click(cx.listener(move |this, _, window, cx| click(this, window, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if !event.keystroke.modifiers.modified()
                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                {
                    action(this, window, cx);
                    cx.stop_propagation();
                }
            }))
    }
    pub(super) fn open_workspace_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.control_ui.show_templates = false;
        self.control_ui.hosting.open = false;
        self.control_ui.remote.close();
        self.control_ui.resources.close();
        self.settings_page = None;
        self.control_ui.preview.clear(cx);
        if self.control_ui.page != Some(page) {}
        if self.control_ui.page != Some(page) {
            self.control_ui.activity_generation += 1;
            self.control_ui.activity_busy = false;
            self.control_ui.automation_selected = None;
            self.control_ui.automation_detail = None;
            self.control_ui.automation_history = false;
            self.control_ui.automation_definition = None;
            self.control_ui.automation_after = None;
            self.control_ui.automation_previous.clear();
            self.control_ui.selected_run = None;
            self.clear_team_integration();
            self.clear_team_recovery();
            self.control_ui.team_run = None;
            self.control_ui.runs_after = None;
            self.control_ui.runs_previous.clear();
            self.control_ui.decisions_after = None;
            self.control_ui.decisions_previous.clear();
            self.control_ui.runs_team = None;
        }
        if self.control_ui.page != Some(page)
            && matches!(page, Page::Inbox | Page::Decisions | Page::Teams)
        {
            self.control_ui.filter_project = None;
            self.control_ui.filter_task = None;
            self.control_ui.filter_kind = NoticeKind::All;
            self.control_ui.filter_status = NoticeStatus::All;
            self.control_ui.inbox.view = inbox::InboxView::Inbox;
            self.reset_inbox_history(cx);
        }
        self.control_ui.editor_generation += 1;
        self.control_ui.app_action_generation += 1;
        self.control_ui.app_action_account = None;
        self.control_ui.app_action_tools.clear();
        self.control_ui.app_action_next = None;
        self.control_ui.app_action_busy = false;
        self.control_ui
            .app_action_search
            .update(cx, |input, cx| input.set_content("", cx));
        self.control_ui.page = Some(page);
        self.control_ui.form = None;
        self.control_ui.error = None;
        self.control_ui.list.scroll_to_reveal_item(0);
        if page == Page::Board {
            self.refresh_board(cx);
        }
        self.refresh_workspace_control(cx);
        if page == Page::Apps {
            self.refresh_composio_apps(cx);
        }
        if page == Page::Harnesses {
            self.refresh_provider_detection(None);
            self.refresh_credential_statuses(cx);
        }
        cx.notify();
    }
    pub(super) fn refresh_workspace_control(&mut self, cx: &mut Context<Self>) {
        self.refresh_inbox(cx);
        self.control_request(Rpc::LoadWorkspaceControl, cx);
        self.refresh_team_activity(true, cx);
        self.start_team_activity_poll(cx);
    }
    fn control_request(&mut self, command: Rpc, cx: &mut Context<Self>) {
        if self.control_ui.busy {
            return;
        }
        self.control_ui.generation += 1;
        let generation = self.control_ui.generation;
        let editor_generation = self.control_ui.editor_generation;
        let saving = matches!(&command, Rpc::SaveWorkspaceRecord { .. });
        let starting = if let Rpc::StartAutomation { id, .. } = &command {
            Some(*id)
        } else {
            None
        };
        let requested_edit = self.control_ui.edit_id;
        let requested_name = self.control_ui.name.read(cx).content().to_owned();
        let requested_prompt = if let Rpc::GenerateWorkflow { prompt, .. } = &command {
            Some(prompt.clone())
        } else {
            None
        };
        self.control_ui.busy = true;
        self.control_ui.generating = requested_prompt.is_some();
        self.control_ui.error = None;
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let response = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || {
                        let response=client.request(Uuid::nil(),Uuid::nil(),command);
                        let rejected=response.as_ref().err().is_some_and(|e|e.downcast_ref::<waku_client::DaemonRejection>().is_some());
                        if response.is_err() && let Some(id)=starting {
                            match client.request(Uuid::nil(),Uuid::nil(),Rpc::GetAutomationRun{id}) {
                                Ok(ResponsePayload::AutomationRun{run})=>return (Ok(ResponsePayload::AutomationRun{run}),false),
                                Ok(ResponsePayload::AutomationMissing{id:missing}) if missing==id=>return (response,rejected),
                                _=>{},
                            }
                        }
                        (response,false)
                    }).await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.control_ui.generation != generation {
                    return;
                }
                this.control_ui.busy = false;
                let (response,confirmed_missing)=response;
                if confirmed_missing {if let Some(id)=starting{this.control_ui.automation_requests.retain(|_,(request,_)|*request!=id);}}
                match response {
                    Ok(ResponsePayload::WorkspaceControl { snapshot }) => {
                        this.install_control_snapshot(snapshot);
                        if saving && this.control_ui.editor_generation==editor_generation {this.control_ui.form = None;}
                        if saving {this.attach_pending_report(cx);}
                        if saving && let Some(proposal) = this.control_ui.accepted_proposal.take() {
                            if this.control_ui.snapshot.records.iter().any(|r| matches!(r, ControlRecord::Action(a) if a.id==proposal.id && a.status==WorkspaceActionStatus::Accepted)) {
                                this.prepare_control_task(proposal.project_id, this.default_harness(), format!("{}\n\n{}", proposal.title, proposal.detail), cx);
                            }
                        }
                    }
                    Ok(ResponsePayload::AutomationRun {run}) => {
                        let page=if run.routine_id.is_some() { Page::Routines } else { Page::Workflows };
                        if this.control_ui.page!=Some(page) { this.open_workspace_page(page,cx); }
                        this.control_ui.automation_requests.retain(|_,(id,_)|*id!=run.id);
                        this.control_ui.automation_selected=Some(run.id);
                        this.control_ui.automation_detail=Some(Rc::new(run));
                        this.control_ui.automation_history=true;
                        this.control_ui.activity_revision+=1;
                        this.refresh_team_activity(true,cx);
                    }
                    Ok(ResponsePayload::WorkflowDraft {mut workflow}) => {
                        if this.control_ui.editor_generation==editor_generation && this.control_ui.page==Some(Page::Workflows) && requested_prompt.as_deref().is_none_or(|prompt|this.control_ui.instructions.read(cx).content()==prompt) {
                            if let Some(id)=requested_edit {workflow.id=id;}
                            if !requested_name.trim().is_empty(){workflow.name=requested_name;}
                            // The model never sees team ids; edit_control_record clears the
                            // current stages, so pick the default from them first.
                            let team=workflow_ui::default_stage_team(&workflow.prompt,&this.control_ui.team_index,this.control_ui.stages.iter().map(|s|s.3));
                            for stage in &mut workflow.stages {stage.team_id=team;}
                            this.edit_control_record(ControlRecord::Workflow(workflow), cx);
                        }else {this.control_ui.error=Some("Workflow editor changed. Generate again from the current instructions.".into());}
                    }
                    Ok(_) => {
                        this.control_ui.error =
                            Some("Unexpected workspace response. Refresh and try again.".into())
                    }
                    Err(error) => { this.control_ui.accepted_proposal = None; this.control_ui.error = Some(error.to_string()); },
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn begin_control_form(&mut self, kind: FormKind, cx: &mut Context<Self>) {
        self.control_ui.editor_generation += 1;
        self.control_ui.form = Some(kind);
        self.control_ui.edit_id = None;
        self.control_ui.pending_report = None;
        self.control_ui.error = None;
        self.control_ui.routine_team = None;
        self.control_ui.routine_workflow = None;
        self.control_ui.members.clear();
        self.refresh_team_graph();
        self.set_team_limit_inputs(waku_client::teams::TeamRunLimits::default(), cx);
        self.control_ui.stages.clear();
        self.control_ui.pending_stages = None;
        self.control_ui.project = self.state.selected_project;
        let (provider, model) = self.default_team_agent();
        self.control_ui.provider = provider;
        self.control_ui.account = None;
        self.control_ui.execution = AgentExecution::default();
        self.control_ui.access = AgentAccess::default();
        for input in [
            &self.control_ui.name,
            &self.control_ui.instructions,
            &self.control_ui.expertise,
            &self.control_ui.model,
            &self.control_ui.interval,
            &self.control_ui.expected_output,
            &self.control_ui.concurrency,
            &self.control_ui.sandbox_target,
        ] {
            input.update(cx, |input, cx| input.set_content("", cx));
        }
        if kind == FormKind::Agent {
            self.control_ui.model.update(cx, |input, cx| {
                input.set_content(model.unwrap_or_default(), cx)
            });
        }
        self.reset_routine_editor(cx);
        cx.notify();
    }
    fn add_control_stage(
        &mut self,
        title: String,
        instructions: String,
        gate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title_input = cx.new(|cx| TextInput::new(window, cx).placeholder("Stage title"));
        title_input.update(cx, |input, cx| input.set_content(title, cx));
        let instructions_input =
            cx.new(|cx| TextInput::new(window, cx).placeholder("Stage instructions"));
        instructions_input.update(cx, |input, cx| input.set_content(instructions, cx));
        self.control_ui.stages.push((
            title_input,
            instructions_input,
            gate,
            None,
            vec![],
            workflow_ui::TransitionUi::new(WorkflowTransition::Next, None, window, cx),
            None,
            false,
            workflow_ui::ActionUi::new(StageAction::Team, window, cx),
        ));
        cx.notify();
    }
    fn edit_control_record(&mut self, record: ControlRecord, cx: &mut Context<Self>) {
        let (kind, instructions) = match &record {
            ControlRecord::Agent(v) => (FormKind::Agent, v.instructions.clone()),
            ControlRecord::Team(v) => (FormKind::Team, v.objective.clone()),
            ControlRecord::Workflow(v) => (FormKind::Workflow, v.prompt.clone()),
            ControlRecord::Routine(v) => (FormKind::Routine, v.instructions.clone()),
            ControlRecord::Artifact(_) | ControlRecord::Action(_) => return,
        };
        self.begin_control_form(kind, cx);
        self.control_ui.edit_id = Some(record.id());
        self.control_ui.name.update(cx, |input, cx| {
            input.set_content(record.name().to_owned(), cx)
        });
        self.control_ui
            .instructions
            .update(cx, |input, cx| input.set_content(instructions, cx));
        match record {
            ControlRecord::Agent(v) => {
                self.control_ui.provider = v.provider;
                self.control_ui.account = v.account_id;
                self.control_ui.execution = v.execution;
                self.control_ui.access = v.access;
                self.control_ui
                    .expected_output
                    .update(cx, |input, cx| input.set_content(v.expected_output, cx));
                self.control_ui.concurrency.update(cx, |input, cx| {
                    input.set_content(v.max_parallel_tasks.to_string(), cx)
                });
                let target = self
                    .control_ui
                    .execution
                    .sandbox_target
                    .clone()
                    .or_else(|| {
                        (self.control_ui.execution.environment
                            == ExecutionEnvironment::NebiusSandbox)
                            .then(|| self.cloud_ui.personal_sandbox.clone())
                            .flatten()
                    });
                self.control_ui.sandbox_target.update(cx, |input, cx| {
                    input.set_content(target.unwrap_or_default(), cx)
                });
                self.control_ui
                    .expertise
                    .update(cx, |input, cx| input.set_content(v.expertise, cx));
                self.control_ui.model.update(cx, |input, cx| {
                    input.set_content(v.model.unwrap_or_default(), cx)
                });
            }
            ControlRecord::Team(v) => {
                self.set_team_limit_inputs(v.limits.unwrap_or_default(), cx);
                self.control_ui.members = v.members;
                self.refresh_team_graph();
            }
            ControlRecord::Routine(v) => {
                self.load_routine_editor(&v, cx);
                self.control_ui.routine_team = v.team_id;
                self.control_ui.routine_workflow = v.workflow_id;
                self.control_ui.project = Some(v.project_id);
                self.control_ui.provider = v.provider;
                self.control_ui.interval.update(cx, |input, cx| {
                    input.set_content(v.interval_minutes.to_string(), cx)
                });
            }
            ControlRecord::Workflow(v) => {
                self.set_team_limit_inputs(v.limits.clone().unwrap_or_default(), cx);
                self.control_ui.project = Some(v.project_id);
                // Window entities must be constructed in update_window, never a worker.
                self.control_ui.pending_stages = Some(v.stages);
            }
            _ => {}
        }
        cx.notify();
    }
    fn save_control_form(&mut self, cx: &mut Context<Self>) {
        // A subagent keeps the id it was promised so it can be attached once saved.
        let pending = self
            .control_ui
            .pending_report
            .as_ref()
            .filter(|_| self.control_ui.form == Some(FormKind::Agent))
            .map(|pending| pending.agent);
        let id = self
            .control_ui
            .edit_id
            .or(pending)
            .unwrap_or_else(Uuid::new_v4);
        let name = self.control_ui.name.read(cx).content().trim().to_owned();
        let instructions = self
            .control_ui
            .instructions
            .read(cx)
            .content()
            .trim()
            .to_owned();
        let Some(kind) = self.control_ui.form else {
            return;
        };
        let record = match kind {
            FormKind::Agent => {
                let concurrency = self
                    .control_ui
                    .concurrency
                    .read(cx)
                    .content()
                    .trim()
                    .to_owned();
                let max_parallel_tasks = if concurrency.is_empty() {
                    1
                } else if let Ok(value) = concurrency.parse::<u16>() {
                    value
                } else {
                    self.control_ui.error = Some("Enter the maximum parallel tasks (1–16).".into());
                    cx.notify();
                    return;
                };
                let mut execution = self.control_ui.execution.clone();
                execution.sandbox_target = Some(
                    self.control_ui
                        .sandbox_target
                        .read(cx)
                        .content()
                        .trim()
                        .to_owned(),
                )
                .filter(|v| !v.is_empty());
                ControlRecord::Agent(AgentProfile {
                    id,
                    name,
                    expertise: self.control_ui.expertise.read(cx).content().to_owned(),
                    instructions,
                    provider: self.control_ui.provider,
                    model: Some(self.control_ui.model.read(cx).content().trim().to_owned())
                        .filter(|v| !v.is_empty()),
                    expected_output: self
                        .control_ui
                        .expected_output
                        .read(cx)
                        .content()
                        .trim()
                        .to_owned(),
                    execution,
                    access: self.control_ui.access.clone(),
                    max_parallel_tasks,
                    account_id: self.control_ui.account,
                })
            }
            FormKind::Team => {
                let limits = match self.read_team_limit_inputs(cx) {
                    Ok(limits) => limits,
                    Err(error) => {
                        self.control_ui.error = Some(error);
                        cx.notify();
                        return;
                    }
                };
                ControlRecord::Team(Team {
                    id,
                    name,
                    objective: instructions,
                    limits: Some(limits),
                    members: self.control_ui.members.clone(),
                })
            }
            FormKind::Workflow => {
                let Some(project_id) = self.control_ui.project else {
                    self.control_ui.error = Some("Choose a project.".into());
                    cx.notify();
                    return;
                };
                ControlRecord::Workflow(Workflow {
                    id,
                    name,
                    project_id,
                    prompt: instructions,
                    limits: Some(match self.read_team_limit_inputs(cx) {
                        Ok(limits) => limits,
                        Err(error) => {
                            self.control_ui.error = Some(error);
                            cx.notify();
                            return;
                        }
                    }),
                    stages: match self.workflow_stage_drafts(cx) {
                        Ok(stages) => stages,
                        Err(error) => {
                            self.control_ui.error = Some(error);
                            cx.notify();
                            return;
                        }
                    },
                })
            }
            FormKind::Routine => {
                let Some(project_id) = self.control_ui.project else {
                    self.control_ui.error = Some("Choose a project.".into());
                    cx.notify();
                    return;
                };
                let schedule = match self.routine_schedule_draft(cx) {
                    Ok(schedule) => schedule,
                    Err(error) => {
                        self.control_ui.error = Some(error);
                        cx.notify();
                        return;
                    }
                };
                let (missed_run_policy, overlap_policy) = self.routine_policies();
                ControlRecord::Routine(Routine {
                    id,
                    name,
                    project_id,
                    instructions,
                    interval_minutes: schedule.interval_minutes,
                    calendar: schedule.calendar,
                    missed_run_policy,
                    overlap_policy,
                    paused: true,
                    next_run: 0,
                    provider: self.control_ui.provider,
                    team_id: self.control_ui.routine_team,
                    workflow_id: self.control_ui.routine_workflow,
                    last_error: None,
                })
            }
        };
        self.control_request(
            Rpc::SaveWorkspaceRecord {
                expected_revision: self.control_ui.snapshot.revision,
                record,
            },
            cx,
        );
    }
    fn prepare_control_task(
        &mut self,
        project_id: Uuid,
        provider: ProviderKind,
        instructions: String,
        cx: &mut Context<Self>,
    ) {
        self.create_session_for(project_id, provider, cx);
        self.control_ui.page = None;
        if let Some(session) = self.selected_session_mut() {
            session.provider = provider;
            session.model = None;
        }
        self.composer
            .update(cx, |input, cx| input.set_content(instructions, cx));
        self.save();
        cx.notify();
    }
    fn prepare_record_task(&mut self, record: ControlRecord, cx: &mut Context<Self>) {
        let project = self.state.selected_project;
        if project.is_none() && matches!(&record, ControlRecord::Agent(_) | ControlRecord::Team(_))
        {
            self.show_toast("Choose a project before creating an agent task");
            self.open_workspace_page(Page::Projects, cx);
            return;
        }
        match record {
            ControlRecord::Agent(agent) => {
                if agent.execution.environment == ExecutionEnvironment::NebiusSandbox {
                    self.show_toast("Sandbox agent execution requires the Teams runtime adapter.");
                    return;
                }
                if let Some(project) = project {
                    self.prepare_control_task(
                        project,
                        agent.provider,
                        format!(
                            "You are {}. Expertise: {}.\n{}",
                            agent.name, agent.expertise, agent.instructions
                        ),
                        cx,
                    );
                    if let Some(session) = self.selected_session_mut() {
                        session.model = agent.model;
                    }
                    self.save();
                }
            }
            ControlRecord::Team(team) => {
                if let Some(project) = project {
                    let mention =
                        waku_client::teams::mentions::tag(&team, &self.control_ui.team_index);
                    // Keep New task; picking a team only inserts an explicit address.
                    // Never combine every member's instructions into a solo prompt.
                    self.prepare_control_task(
                        project,
                        self.state.last_provider,
                        format!("{mention} {}", team.objective),
                        cx,
                    );
                }
            }
            ControlRecord::Workflow(workflow) => {
                let mut prompt = format!(
                    "Workflow: {}\n{}\nExecute the following stages in order. Require the user's explicit decision at each marked gate. Show progress and keep all generated documents as artifacts.\n",
                    workflow.name, workflow.prompt
                );
                for (i, stage) in workflow.stages.iter().enumerate() {
                    prompt.push_str(&format!(
                        "\n{}. {}{}\n{}\n",
                        i + 1,
                        stage.title,
                        if stage.requires_decision {
                            " [User decision required]"
                        } else {
                            ""
                        },
                        stage.instructions
                    ));
                }
                self.prepare_control_task(workflow.project_id, self.default_harness(), prompt, cx);
            }
            ControlRecord::Routine(routine) => self.prepare_control_task(
                routine.project_id,
                routine.provider,
                routine.instructions,
                cx,
            ),
            ControlRecord::Artifact(_) | ControlRecord::Action(_) => {}
        }
    }
    pub(super) fn render_workspace_nav(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = Theme::current(cx);
        let mut nav = div()
            .id("workspace-navigation")
            .px(px(10.0))
            .flex_none()
            .max_h(gpui::relative(0.58))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.0));
        for (index, page) in [
            Page::Board,
            Page::Decisions,
            Page::Teams,
            Page::Routines,
            Page::Workflows,
            Page::Artifacts,
            Page::Apps,
            Page::Harnesses,
        ]
        .into_iter()
        .enumerate()
        {
            if index == 0 || page == Page::Apps {
                nav = nav.child(
                    div()
                        .mt(px(12.0))
                        .mb(px(4.0))
                        .px(px(8.0))
                        .text_size(sp(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_tertiary)
                        .child(if index == 0 { "Work" } else { "Workspace" }),
                );
            }
            let selected = self.control_ui.page == Some(page);
            let label = page.label();
            let mut button = self
                .control_button(
                    format!("workspace-nav-{label}"),
                    "",
                    cx,
                    move |this, _, cx| this.open_workspace_page(page, cx),
                )
                .w_full()
                .justify_start()
                .px(px(8.0))
                .gap(px(10.0))
                .h(px(32.0))
                .border_0()
                .bg(if selected {
                    theme.accent_soft
                } else {
                    gpui::transparent_black()
                })
                .child(
                    div()
                        .size(px(20.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            page.icon(),
                            14.0,
                            if selected {
                                theme.accent
                            } else {
                                theme.text_secondary
                            },
                        )),
                )
                .child(div().min_w_0().truncate().child(label));
            if page == Page::Inbox && self.inbox_unread_count() > 0 {
                button = button.child(
                    div()
                        .ml_auto()
                        .text_size(sp(12.0))
                        .text_color(theme.text_secondary)
                        .child(self.inbox_unread_count().to_string()),
                );
            }
            nav = nav.child(button);
        }
        nav
    }
    pub(super) fn render_workspace_header(&self, page: Page, cx: &mut Context<Self>) -> Div {
        let theme = Theme::workspace(cx);
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .max_w(gpui::relative(1.0))
            .gap(px(8.0));
        if page == Page::Artifacts {
            actions = actions.child(self.control_button(
                "artifact-deployment-library",
                "Deployments",
                cx,
                |this, _, cx| this.open_hosting_library(cx),
            ));
        }
        if page == Page::Teams {
            actions = actions.child(self.render_team_view_tabs(cx));
        }
        if matches!(page, Page::Workflows | Page::Routines) {
            let history = self.control_ui.automation_history;
            actions = actions.child(
                segmented_track(&theme)
                    .child(
                        segment("automation-definitions", "Definitions", !history, &theme)
                            .on_activation(cx, |this, _, cx| {
                                this.control_ui.automation_history = false;
                                this.control_ui.automation_selected = None;
                                this.control_ui.activity_revision += 1;
                                cx.notify();
                            }),
                    )
                    .child(
                        segment("automation-runs", "Runs", history, &theme).on_activation(
                            cx,
                            |this, _, cx| {
                                this.control_ui.automation_history = true;
                                this.control_ui.automation_selected = None;
                                this.control_ui.automation_definition = None;
                                this.control_ui.automation_after = None;
                                this.control_ui.automation_previous.clear();
                                this.refresh_team_activity(true, cx);
                                cx.notify();
                            },
                        ),
                    ),
            );
        }
        let busy =
            self.control_ui.busy || self.control_ui.apps_busy || self.control_ui.activity_busy;
        actions = actions.child(
            self.control_button("workspace-refresh", "", cx, |this, _, cx| {
                this.refresh_workspace_control(cx);
                if this.control_ui.page == Some(Page::Apps) {
                    this.refresh_composio_apps(cx);
                }
                if this.control_ui.page == Some(Page::Board) {
                    this.refresh_board(cx);
                }
            })
            .size(px(32.0))
            .p_0()
            .justify_center()
            .border_0()
            .opacity(if busy { 0.45 } else { 1.0 })
            .tooltip(Tooltip::text(if busy { "Refreshing" } else { "Refresh" }))
            .child(icon("icons/rotate-cw.svg", 16.0, theme.text_secondary)),
        );
        let form = match page {
            Page::Teams => Some((FormKind::Team, "New team")),
            Page::Routines => Some((FormKind::Routine, "New routine")),
            Page::Workflows => Some((FormKind::Workflow, "New workflow")),
            _ => None,
        };
        let has_records = !matches!(self.control_ui.rows.first(), None | Some(Row::Empty(_)));
        let templates_page = match page {
            Page::Teams => !self.control_ui.runs_tab,
            Page::Workflows | Page::Routines => !self.control_ui.automation_history,
            _ => false,
        };
        if templates_page && has_records {
            let showing = self.control_ui.show_templates;
            actions = actions.child(self.control_button_icon(
                "workspace-templates",
                if showing {
                    "icons/arrow-left.svg"
                } else {
                    "icons/sparkle.svg"
                },
                if showing { "Back to list" } else { "Templates" },
                if showing {
                    ControlTone::Secondary
                } else {
                    ControlTone::Ghost
                },
                cx,
                |this, _, cx| {
                    this.control_ui.show_templates = !this.control_ui.show_templates;
                    cx.notify();
                },
            ));
        }
        if let Some((kind, label)) = form {
            actions = actions.child(self.control_button(
                "workspace-create",
                label,
                cx,
                move |this, window, cx| {
                    this.begin_control_form(kind, cx);
                    this.control_ui.name.read(cx).focus().focus(window, cx);
                },
            ));
        }
        if page == Page::Teams {
            actions = actions.child(self.control_button(
                "workspace-new-agent",
                "New agent",
                cx,
                |this, window, cx| {
                    this.begin_control_form(FormKind::Agent, cx);
                    this.control_ui.name.read(cx).focus().focus(window, cx);
                },
            ));
        }
        if page == Page::Projects {
            actions = actions.child(self.control_button_icon(
                "workspace-open-project",
                "icons/folder.svg",
                "Open folder",
                ControlTone::Primary,
                cx,
                |this, _, cx| this.add_project(cx),
            ));
        }
        div()
            .w_full()
            .flex_none()
            .pb(px(16.0))
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(20.0))
            .text_color(theme.text)
            .child(
                div().flex_1().min_w(px(140.0)).flex().flex_col().child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .size(px(32.0))
                                .flex_none()
                                .rounded(px(9.0))
                                .bg(theme.accent_soft)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(page.icon(), 16.0, theme.accent)),
                        )
                        .child(
                            div()
                                .text_size(sp(22.0))
                                .line_height(sp(28.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(page.label()),
                        ),
                ),
            )
            .child(actions)
    }
    fn control_rows(&self, page: Page, app_columns: usize, cx: &App) -> Vec<Row> {
        if page == Page::Inbox {
            let mut rows = self.inbox_history_rows();
            if rows.is_empty() {
                rows.push(Row::Empty("No notifications match these filters."));
            }
            return rows;
        }
        let mut rows = Vec::new();
        match page {
            Page::Inbox | Page::Decisions => rows.extend(
                self.workspace_notices()
                    .into_iter()
                    .filter(|n| {
                        page != Page::Decisions
                            || (n.pending
                                && matches!(
                                    n.kind,
                                    NoticeKind::Decision
                                        | NoticeKind::Approval
                                        | NoticeKind::Question
                                        | NoticeKind::Proposal
                                ))
                    })
                    .filter(|n| {
                        self.control_ui
                            .filter_project
                            .is_none_or(|id| n.project == Some(id))
                    })
                    .filter(|n| {
                        self.control_ui
                            .filter_task
                            .is_none_or(|id| n.task == Some(id))
                    })
                    .filter(|n| {
                        self.control_ui.filter_kind == NoticeKind::All
                            || self.control_ui.filter_kind == n.kind
                    })
                    .filter(|n| match self.control_ui.filter_status {
                        NoticeStatus::All => true,
                        NoticeStatus::Pending => n.pending,
                        NoticeStatus::Resolved => !n.pending,
                    })
                    .map(|notice| match &notice.decision {
                        Some(decision) => Row::TeamDecision(decision.clone()),
                        None => Row::Notice(notice),
                    }),
            ),
            Page::Dashboard | Page::Tasks => {
                let mut sessions = self
                    .state
                    .sessions
                    .iter()
                    .filter(|session| session.has_started())
                    .filter(|session| {
                        page != Page::Decisions || session.status == SessionStatus::Waiting
                    })
                    .collect::<Vec<_>>();
                sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
                if page == Page::Dashboard {
                    rows.extend(
                        self.control_ui
                            .team_runs
                            .iter()
                            .cloned()
                            .map(|run| Row::TeamRun(Rc::new(run))),
                    );
                    sessions.retain(|s| s.team_assignment.is_none());
                }
                rows.extend(sessions.into_iter().map(|s| Row::Task(s.id)));
            }
            Page::Teams if self.control_ui.runs_tab => rows.extend(self.team_activity_rows()),
            Page::Projects => rows.extend(
                self.state
                    .projects
                    .iter()
                    .map(|project| Row::Project(project.id)),
            ),
            Page::Apps => {
                let query = self
                    .control_ui
                    .app_search
                    .read(cx)
                    .content()
                    .trim()
                    .to_lowercase();
                if self.control_ui.apps_connected_only {
                    rows.extend(
                        self.control_ui
                            .app_accounts
                            .iter()
                            .filter(|a| a.toolkit.to_lowercase().contains(&query))
                            .map(|a| {
                                Row::Account(a.toolkit.clone(), a.id.clone(), a.status.clone())
                            }),
                    );
                } else {
                    let configs = self
                        .control_ui
                        .app_configs
                        .iter()
                        .filter(|a| {
                            a.toolkit.to_lowercase().contains(&query)
                                || a.name.to_lowercase().contains(&query)
                                || a.description.to_lowercase().contains(&query)
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    rows.extend(
                        configs
                            .chunks(app_columns)
                            .map(|pair| Row::AppPair(pair.to_vec(), app_columns)),
                    );
                }
            }
            _ => {
                let profiles: HashMap<_, _> = self
                    .control_ui
                    .snapshot
                    .records
                    .iter()
                    .filter_map(|r| match r {
                        ControlRecord::Agent(agent) => Some((agent.id, agent)),
                        _ => None,
                    })
                    .collect();
                if page == Page::Teams {
                    // Teams read as org charts first, then every agent in one
                    // roster, the way Paperclip pairs its chart with its list.
                    let teams: Vec<_> = self
                        .control_ui
                        .snapshot
                        .records
                        .iter()
                        .filter_map(|r| match r {
                            ControlRecord::Team(team) => Some(team),
                            _ => None,
                        })
                        .collect();
                    let agents: Vec<_> = self
                        .control_ui
                        .snapshot
                        .records
                        .iter()
                        .filter_map(|r| match r {
                            ControlRecord::Agent(agent) => Some(agent),
                            _ => None,
                        })
                        .collect();
                    if !teams.is_empty() {
                        rows.push(Row::Section("Teams", teams.len()));
                    }
                    for team in &teams {
                        rows.push(Row::TeamGraph(Rc::new(team_graph::Graph::new(
                            Some((*team).clone()),
                            &team.members,
                            &profiles,
                        ))));
                    }
                    if !agents.is_empty() {
                        rows.push(Row::Section("Agents", agents.len()));
                    }
                    let last = agents.len().saturating_sub(1);
                    for (index, agent) in agents.into_iter().enumerate() {
                        let teams = teams
                            .iter()
                            .filter_map(|team| {
                                team.members
                                    .iter()
                                    .find(|m| m.agent_id == agent.id)
                                    .map(|m| (team.name.clone(), m.parent_id.is_none()))
                            })
                            .collect();
                        rows.push(Row::Roster(Rc::new(RosterRow {
                            agent: agent.clone(),
                            teams,
                            first: index == 0,
                            last: index == last,
                        })));
                    }
                }
                for record in &self.control_ui.snapshot.records {
                    if matches!(
                        (page, record),
                        (Page::Workflows, ControlRecord::Workflow(_))
                            | (Page::Routines, ControlRecord::Routine(_))
                            | (Page::Artifacts, ControlRecord::Artifact(_))
                    ) {
                        rows.push(Row::Record(record.clone()));
                    }
                }
            }
        }
        if matches!(page, Page::Workflows | Page::Routines) && self.control_ui.automation_history {
            return self.automation_rows();
        }
        if matches!(page, Page::Dashboard | Page::Inbox | Page::Decisions) {
            rows.extend(
                self.control_ui
                    .automation_runs
                    .iter()
                    .filter(|r| {
                        self.control_ui
                            .filter_project
                            .is_none_or(|p| r.project_id == p)
                            && self
                                .control_ui
                                .filter_task
                                .is_none_or(|t| r.stages.iter().any(|s| s.task_id == t))
                            && (page != Page::Decisions
                                || r.status == AutomationStatus::WaitingDecision)
                            && (page != Page::Inbox
                                || ((self.control_ui.filter_kind == NoticeKind::All
                                    || self.control_ui.filter_kind == NoticeKind::Decision
                                        && r.status == AutomationStatus::WaitingDecision
                                    || self.control_ui.filter_kind == NoticeKind::Issue
                                        && r.status == AutomationStatus::Blocked
                                    || self.control_ui.filter_kind == NoticeKind::Completed
                                        && r.status == AutomationStatus::Completed)
                                    && match self.control_ui.filter_status {
                                        NoticeStatus::All => true,
                                        NoticeStatus::Pending => matches!(
                                            r.status,
                                            AutomationStatus::WaitingDecision
                                                | AutomationStatus::Blocked
                                        ),
                                        NoticeStatus::Resolved => matches!(
                                            r.status,
                                            AutomationStatus::Completed
                                                | AutomationStatus::Canceled
                                                | AutomationStatus::Skipped
                                        ),
                                    }))
                    })
                    .cloned()
                    .map(|r| Row::Automation(Rc::new(r))),
            );
        }
        if page == Page::Inbox {
            rows = self.inbox_rows(rows);
        }
        if rows.is_empty() {
            rows.push(Row::Empty(match page {
                Page::Dashboard | Page::Tasks => "Your tasks will appear here.",
                Page::Inbox => "No actions match these filters.",
                Page::Decisions => "Approvals, questions and reviews from your agents land here the moment they need you.",
                Page::Teams => "Create an agent, then build a team.",
                Page::Workflows => "Describe a workflow to create its stages.",
                Page::Routines => "Create a routine for recurring agent work.",
                Page::Artifacts => "Documents created by your agents will appear here.",
                Page::Apps if self.control_ui.apps_busy => "Loading apps…",
                Page::Apps
                    if !self
                        .control_ui
                        .app_search
                        .read(cx)
                        .content()
                        .trim()
                        .is_empty() =>
                {
                    "No apps match your search."
                }
                Page::Apps if self.control_ui.apps_connected_only => "No connected accounts yet.",
                Page::Apps => "No apps available. Refresh or check your Ion account connection.",
                _ => "Nothing here yet.",
            }));
        }
        rows
    }
    pub(super) fn render_workspace_page(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::workspace(cx);
        if self.control_ui.hosting.open {
            return self.render_hosting(cx);
        }
        if self.control_ui.preview.artifact.is_some() {
            return self.render_document_preview(cx);
        }
        if page == Page::Artifacts {
            return self.render_artifacts_page(window, cx);
        }
        if page == Page::Board {
            return self.render_board_page(window, cx);
        }
        if page == Page::Harnesses {
            return div()
                .id("workspace-harnesses")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(28.0))
                .py(px(16.0))
                .child(
                    div()
                        .w_full()
                        .max_w(px(1280.0))
                        .mx_auto()
                        .flex()
                        .flex_col()
                        .gap(px(16.0))
                        .child(self.render_workspace_header(page, cx))
                        .child(self.render_providers_settings(cx))
                        .child(self.render_models_speech_settings(cx)),
                )
                .into_any_element();
        }
        if let Some(stages) = self.control_ui.pending_stages.take() {
            for stage in stages {
                let team_id = stage.team_id;
                let formats = stage.required_formats;
                let retry = stage.retry;
                let inherit_workspace = stage.inherit_workspace;
                let transition =
                    workflow_ui::TransitionUi::new(stage.transition, stage.max_rounds, window, cx);
                let action = workflow_ui::ActionUi::new(stage.action, window, cx);
                self.add_control_stage(
                    stage.title,
                    stage.instructions,
                    stage.requires_decision,
                    window,
                    cx,
                );
                if let Some(stage) = self.control_ui.stages.last_mut() {
                    stage.3 = team_id;
                    stage.4 = formats;
                    stage.5 = transition;
                    stage.6 = retry;
                    stage.7 = inherit_workspace;
                    stage.8 = action;
                }
            }
        }
        use std::hash::{Hash, Hasher};
        let app_columns = if f32::from(window.viewport_size().width)
            - self.sidebar_rendered_width
            - self.right_panel_rendered_width
            - 56.0
            >= 760.0
        {
            2
        } else {
            1
        };
        let mut key = std::collections::hash_map::DefaultHasher::new();
        page.hash(&mut key);
        app_columns.hash(&mut key);
        self.state.projects.len().hash(&mut key);
        self.control_ui.snapshot.revision.hash(&mut key);
        self.control_ui.activity_revision.hash(&mut key);
        self.control_ui.runs_tab.hash(&mut key);
        self.control_ui.selected_run.hash(&mut key);
        self.control_ui.automation_history.hash(&mut key);
        self.control_ui.automation_selected.hash(&mut key);
        self.control_ui.automation_definition.hash(&mut key);
        self.control_ui.automation_after.hash(&mut key);
        self.control_ui.filter_project.hash(&mut key);
        self.control_ui.filter_task.hash(&mut key);
        self.control_ui.filter_kind.hash(&mut key);
        self.control_ui.filter_status.hash(&mut key);
        self.control_ui.inbox.snapshot.revision.hash(&mut key);
        self.control_ui.inbox.loaded.hash(&mut key);
        self.control_ui.inbox.view.hash(&mut key);
        self.control_ui.apps_generation.hash(&mut key);
        self.control_ui.apps_busy.hash(&mut key);
        self.control_ui.apps_connected_only.hash(&mut key);
        self.control_ui.app_search.read(cx).content().hash(&mut key);
        for session in &self.state.sessions {
            (session.id, session.updated_at, session.status as u8).hash(&mut key);
        }
        for project in &self.state.projects {
            project.id.hash(&mut key);
        }
        for account in &self.gateway_accounts {
            (&account.id, &account.status).hash(&mut key);
        }
        for (id, runtime) in &self.runtimes {
            id.hash(&mut key);
            runtime
                .pending_permission
                .as_ref()
                .map(|p| &p.request_id)
                .hash(&mut key);
            runtime
                .pending_user_input
                .as_ref()
                .map(|p| &p.request_id)
                .hash(&mut key);
            runtime.pending_computer_approval.is_some().hash(&mut key);
            runtime.last_driver_error.hash(&mut key);
        }
        let key = key.finish();
        if self.control_ui.rows_key != key {
            let rows = Rc::new(self.control_rows(page, app_columns, cx));
            self.control_ui.list.reset(rows.len());
            self.control_ui.rows = rows;
            self.control_ui.rows_key = key;
        }
        let rows = self.control_ui.rows.clone();
        let weak = cx.entity().downgrade();
        let mut content = div()
            .track_focus(&self.control_ui.focus)
            .when(self.control_ui.form.is_some(), |content| {
                content.key_context("WorkspaceControlEditor")
            })
            .on_action(cx.listener(|this, _: &DismissControlEditor, _, cx| {
                if this.control_ui.form.is_none()
                    || this.menus.borrow().values().any(|menu| menu.is_open())
                {
                    cx.propagate();
                    return;
                }
                this.control_ui.editor_generation += 1;
                this.control_ui.form = None;
                cx.notify();
            }))
            .tab_group()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(1280.0))
            .mx_auto()
            .gap(px(16.0))
            .child(self.render_workspace_header(page, cx));
        if page == Page::Inbox {
            content = content.child(self.render_inbox_toolbar(cx));
            if let Some(error) = &self.control_ui.inbox.error {
                content = content.child(
                    div()
                        .text_size(sp(13.0))
                        .text_color(theme.danger)
                        .child(error.clone()),
                );
            }
        }
        // An open editor shows its own error beside Save, where the eye is.
        if let Some(error) = self
            .control_ui
            .error
            .as_ref()
            .filter(|_| self.control_ui.form.is_none())
        {
            content = content.child(
                div()
                    .text_size(sp(13.0))
                    .text_color(theme.danger)
                    .child(error.clone()),
            );
        }
        if let Some(error) = &self.control_ui.integration_error {
            content = content.child(
                div()
                    .text_size(sp(13.0))
                    .text_color(theme.danger)
                    .child(error.clone()),
            );
        }
        if let Some(error) = &self.control_ui.activity_error {
            content = content.child(
                div()
                    .text_size(sp(13.0))
                    .text_color(theme.danger)
                    .child(error.clone()),
            );
        }
        if page == Page::Teams && self.control_ui.runs_tab {
            content = content.child(self.render_team_activity_header(cx));
        }
        if matches!(page, Page::Workflows | Page::Routines) && self.control_ui.automation_history {
            content = content.child(self.render_automation_header(cx));
        }
        if page == Page::Dashboard {
            let active = self.state.sessions.iter().filter(|s| s.is_busy()).count();
            let decisions = self
                .state
                .sessions
                .iter()
                .filter(|s| s.status == SessionStatus::Waiting && s.team_assignment.is_none())
                .count()
                + self.control_ui.pending_team_decisions as usize
                + self.control_ui.automation_pending as usize;
            let agents = self
                .control_ui
                .snapshot
                .records
                .iter()
                .filter(|r| matches!(r, ControlRecord::Agent(_)))
                .count();
            content = content.child(
                div()
                    .p(px(20.0))
                    .rounded(px(12.0))
                    .bg(linear_gradient(
                        135.0,
                        linear_color_stop(theme.raised, 0.0),
                        linear_color_stop(theme.sidebar_drag_background, 1.0),
                    ))
                    .text_color(theme.text)
                    .text_size(sp(15.0))
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .child(icon("icons/ion.svg", 28.0, theme.accent))
                    .child(format!(
                        "{} projects   ·   {} active tasks   ·   {} agents   ·   {} decisions",
                        self.state.projects.len(),
                        active,
                        agents,
                        decisions
                    )),
            );
        }
        if page == Page::Apps {
            content = content.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div().flex_1().min_w_0().child(
                            TextField::new("apps-search", self.control_ui.app_search.clone())
                                .icon("icons/search.svg", 14.0)
                                .toolbar()
                                .w_full(),
                        ),
                    )
                    .child(self.control_button(
                        "apps-search-submit",
                        "Search",
                        cx,
                        |this, _, cx| {
                            this.control_ui.apps_after = None;
                            this.control_ui.apps_previous.clear();
                            this.refresh_composio_apps(cx);
                        },
                    ))
                    .when(!self.control_ui.apps_previous.is_empty(), |row| {
                        row.child(self.control_button(
                            "apps-previous",
                            "Previous",
                            cx,
                            |this, _, cx| {
                                if this.control_ui.apps_busy {
                                    return;
                                }
                                if let Some(cursor) = this.control_ui.apps_previous.pop() {
                                    this.control_ui.apps_after = cursor.clone();
                                    this.load_composio_apps(cursor, cx);
                                }
                            },
                        ))
                    })
                    .when(self.control_ui.apps_next.is_some(), |row| {
                        row.child(self.control_button("apps-next", "Next", cx, |this, _, cx| {
                            if this.control_ui.apps_busy {
                                return;
                            }
                            if let Some(cursor) = this.control_ui.apps_next.clone() {
                                this.control_ui
                                    .apps_previous
                                    .push(this.control_ui.apps_after.clone());
                                this.control_ui.apps_after = Some(cursor.clone());
                                this.load_composio_apps(Some(cursor), cx);
                            }
                        }))
                    })
                    .child(
                        self.control_button(
                            "manage-app-connections",
                            "",
                            cx,
                            |this, window, cx| {
                                this.open_settings_action(&OpenSettings, window, cx);
                                this.open_settings_page(SettingsPage::Providers, cx);
                            },
                        )
                        .size(px(32.0))
                        .p_0()
                        .border_0()
                        .justify_center()
                        .tooltip(Tooltip::text("App settings"))
                        .child(icon(
                            "icons/settings.svg",
                            16.0,
                            theme.text_secondary,
                        )),
                    ),
            );
            let connected = self.control_ui.apps_connected_only;
            content = content.child(
                div().flex().child(
                    segmented_track(&theme)
                        .child(
                            segment("apps-all", "All apps", !connected, &theme).on_activation(
                                cx,
                                |this, _, cx| {
                                    this.control_ui.apps_connected_only = false;
                                    this.control_ui.apps_after = None;
                                    this.control_ui.apps_previous.clear();
                                    this.refresh_composio_apps(cx);
                                    cx.notify();
                                },
                            ),
                        )
                        .child(
                            segment("apps-connected", "Connected", connected, &theme)
                                .on_activation(cx, |this, _, cx| {
                                    this.control_ui.apps_connected_only = true;
                                    this.control_ui.apps_after = None;
                                    this.control_ui.apps_previous.clear();
                                    this.refresh_composio_apps(cx);
                                    cx.notify();
                                }),
                        ),
                ),
            );
        }
        if matches!(page, Page::Inbox | Page::Decisions) {
            content = content.child(self.render_workspace_filters(cx));
            content = content.child(self.render_team_decision_pages(cx));
            if self.control_ui.automation_cursor.is_some()
                || !self.control_ui.automation_previous.is_empty()
            {
                content = content.child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .text_size(sp(12.5))
                                .text_color(theme.text_secondary)
                                .child("Workflow runs"),
                        )
                        .child(self.render_automation_header(cx)),
                );
            }
        }
        if matches!(page, Page::Inbox | Page::Dashboard) {
            content = content.child(self.render_team_collection_pages(cx));
        }
        let templates_available = match page {
            Page::Teams => !self.control_ui.runs_tab,
            Page::Workflows | Page::Routines => !self.control_ui.automation_history,
            _ => false,
        };
        let empty = rows.len() == 1 && matches!(rows[0], Row::Empty(_));
        let collection = if templates_available && self.control_ui.show_templates {
            self.render_control_starters(page, window, cx)
        } else if page == Page::Teams
            && !self.control_ui.runs_tab
            && !self.control_ui.team_list
            && !empty
        {
            self.render_org_canvas(window, cx)
        } else if empty {
            let Row::Empty(message) = rows[0] else {
                unreachable!()
            };
            if match page {
                Page::Teams => !self.control_ui.runs_tab,
                Page::Workflows | Page::Routines => !self.control_ui.automation_history,
                _ => false,
            } {
                self.render_control_starters(page, window, cx)
            } else {
                let title = match page {
                    Page::Decisions | Page::Inbox => Some("The pass is clear"),
                    _ => None,
                };
                div()
                    .w_full()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .pb(px(64.0))
                    .gap(px(10.0))
                    .child(
                        avatar_tile(56.0, theme.accent_soft, gpui::transparent_black())
                            .rounded(px(16.0))
                            .mb(px(6.0))
                            .child(icon(page.icon(), 24.0, theme.accent)),
                    )
                    .when_some(title, |empty, title| {
                        empty.child(
                            div()
                                .text_size(sp(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(title),
                        )
                    })
                    .child(
                        div()
                            .max_w(px(420.0))
                            .text_center()
                            .text_size(sp(13.5))
                            .line_height(sp(20.0))
                            .text_color(theme.text_secondary)
                            .child(message),
                    )
                    .into_any_element()
            }
        } else {
            div()
                .id("workspace-records")
                .w_full()
                .flex_1()
                .min_h_0()
                .relative()
                .child(
                    list(self.control_ui.list.clone(), move |index, _, cx| {
                        weak.upgrade()
                            .map(|entity| {
                                // A row fills the list's width rather than its own content.
                                entity.update(cx, |this, cx| {
                                    div()
                                        .w_full()
                                        .child(this.render_control_row(
                                            rows[index].clone(),
                                            index,
                                            cx,
                                        ))
                                        .into_any_element()
                                })
                            })
                            .unwrap_or_else(|| div().into_any_element())
                    })
                    .size_full(),
                )
                .child(scrollbar::vertical(
                    &self.control_ui.list,
                    &self.control_ui.scrollbar,
                ))
                .into_any_element()
        };
        if self.control_ui.form.is_some() {
            let show_collection = f32::from(window.viewport_size().width)
                - self.sidebar_rendered_width
                - self.right_panel_rendered_width
                >= 900.0;
            content = content.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(24.0))
                    .when(show_collection, |row| {
                        row.child(div().flex_1().min_w_0().flex().flex_col().child(collection))
                    })
                    .child(self.render_control_form(window, cx)),
            );
        } else {
            content = content.child(collection);
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px(px(28.0))
            .py(px(16.0))
            .child(content)
            .into_any_element()
    }
    fn render_control_row(&self, row: Row, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let app_toolkit = match &row {
            Row::Account(toolkit, _, _) => Some(toolkit.clone()),
            _ => None,
        };
        let mut body = div()
            .min_h(px(72.0))
            .px(px(16.0))
            .py(px(14.0))
            .mx(px(2.0))
            .mb(px(10.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(theme.ticket_border)
            .bg(theme.ticket)
            .shadow(crate::ui::elevation(&theme, crate::ui::Elevation::Rest))
            .flex()
            .items_center()
            .gap(px(14.0));
        let mut actions = div().flex_none().flex().items_center().gap(px(6.0));
        // Agents and tasks wear their harness mark; definitions wear their
        // page glyph on lime-soft; anything with a lifecycle shows a pill.
        let mut mark: Option<ProviderKind> = None;
        let mut pill: Option<Div> = None;
        let (title, detail, icon_path) = match row {
            Row::Inbox(row) => return self.render_inbox_row(row, index, cx),
            Row::InboxEvent(entry) => return self.render_inbox_history_row(entry, cx),
            Row::Automation(run) => return self.render_automation_row(run, None, cx),
            Row::AutomationStage(run, index) => {
                return self.render_automation_row(run, Some(index), cx);
            }
            Row::TeamDecision(decision) => return self.render_team_decision_row(decision, cx),
            Row::RecoveryFile(index, row) => return self.render_team_recovery_file(index, row, cx),
            Row::RecoveryApp(row) => return self.render_team_recovery_app(row, cx),
            Row::RecoveryRemote(row) => return self.render_team_recovery_remote(row, cx),
            Row::TeamRun(run) => return self.render_team_run_row(run, cx),
            Row::Assignment(row) => return self.render_team_assignment_row(row, cx),
            Row::SourceChange(index, row) => return self.render_team_source_change(index, row, cx),
            Row::SourceDiffLine(index, line) => {
                return self.render_team_source_diff_line(index, line, cx);
            }
            Row::SourceConflict(conflict) => {
                return div()
                    .py(px(10.0))
                    .text_size(sp(13.0))
                    .text_color(theme.danger)
                    .child(conflict)
                    .into_any_element();
            }
            Row::TeamGraph(graph) => return self.render_team_graph(graph, cx),
            Row::Section(label, count) => {
                return roster_ui::render_section_heading(label, count, &theme);
            }
            Row::Roster(row) => return self.render_roster_row(row, cx),
            Row::AppPair(configs, columns) => {
                let mut pair = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap(px(14.0))
                    .px(px(2.0))
                    .pb(px(14.0));
                let count = configs.len();
                for config in configs {
                    let account = self
                        .control_ui
                        .app_accounts
                        .iter()
                        .find(|a| a.toolkit == config.toolkit && a.status == "ACTIVE");
                    let id = config.id.clone();
                    let mut footer = div().mt(px(14.0)).flex().items_center().gap(px(8.0));
                    if let Some(account) = account {
                        let account_id = account.id.clone();
                        footer = footer
                            .child(status_pill(
                                "icons/check.svg",
                                "Connected",
                                theme.accent,
                                theme.accent_soft,
                            ))
                            .child(div().flex_1())
                            .child(self.control_button_tone(
                                format!("app-disconnect-{}", account.id),
                                "Disconnect",
                                ControlTone::Ghost,
                                cx,
                                move |this, _, cx| {
                                    this.disconnect_composio_app(account_id.clone(), cx)
                                },
                            ));
                    } else {
                        let (label, available) = if id.starts_with("configure:") {
                            ("Configure", true)
                        } else if id.starts_with("available:") {
                            ("Available", false)
                        } else if id.starts_with("unavailable:") {
                            ("Unavailable", false)
                        } else {
                            ("Connect", true)
                        };
                        footer = footer.child(div().flex_1());
                        footer = if available {
                            footer.child(self.control_button(
                                format!("app-connect-{id}"),
                                label,
                                cx,
                                move |this, _, cx| {
                                    if account_is_active(this, &id) {
                                        return;
                                    }
                                    this.connect_composio_app(id.clone(), cx);
                                },
                            ))
                        } else {
                            footer.child(
                                div()
                                    .text_size(sp(12.0))
                                    .text_color(theme.text_tertiary)
                                    .child(label),
                            )
                        };
                    }
                    let tile = div()
                        .flex_1()
                        .min_w_0()
                        .p(px(16.0))
                        .rounded(px(14.0))
                        .border_1()
                        .border_color(theme.ticket_border)
                        .bg(theme.ticket)
                        .shadow(elevation(&theme, Elevation::Rest))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(14.0))
                                .child(
                                    avatar_tile(40.0, theme.raised, theme.border)
                                        .child(self.app_mark(&config.toolkit, 26.0, &theme, cx)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .text_size(sp(14.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text)
                                                .truncate()
                                                .child(config.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .h(sp(36.0))
                                                .text_size(sp(12.5))
                                                .line_height(sp(18.0))
                                                .text_color(theme.text_secondary)
                                                .line_clamp(2)
                                                .child(if config.description.is_empty() {
                                                    SharedString::from("Connected app")
                                                } else {
                                                    config.description.clone().into()
                                                }),
                                        ),
                                ),
                        )
                        .child(footer);
                    pair = pair.child(tile);
                }
                if count == 1 && columns == 2 {
                    pair = pair.child(div().flex_1());
                }
                return pair.into_any_element();
            }
            Row::Notice(notice) => {
                let project = notice
                    .project
                    .and_then(|id| self.state.projects.iter().find(|p| p.id == id))
                    .map(|p| p.name.as_str())
                    .unwrap_or("Workspace");
                let task = notice
                    .task
                    .and_then(|id| self.state.sessions.iter().find(|s| s.id == id))
                    .map(|s| s.display_title())
                    .unwrap_or("");
                let mut status = if notice.pending {
                    "Needs action"
                } else {
                    "Resolved"
                };
                if let Some(ControlRecord::Action(action)) = &notice.record {
                    status = match action.status {
                        WorkspaceActionStatus::Pending => "Needs action",
                        WorkspaceActionStatus::Accepted => "Accepted",
                        WorkspaceActionStatus::Declined => "Declined",
                    };
                    if action.status == WorkspaceActionStatus::Pending {
                        let accept = action.clone();
                        let decline = action.clone();
                        actions = actions
                            .child(self.control_button(
                                format!("action-accept-{}", action.id),
                                "Accept",
                                cx,
                                move |this, _, cx| {
                                    this.resolve_workspace_action(accept.clone(), true, cx)
                                },
                            ))
                            .child(self.control_button_tone(
                                format!("action-decline-{}", action.id),
                                "Decline",
                                ControlTone::Ghost,
                                cx,
                                move |this, _, cx| {
                                    this.resolve_workspace_action(decline.clone(), false, cx)
                                },
                            ));
                    }
                }
                if let Some(run_id) = notice.run {
                    actions = actions.child(self.control_button(
                        format!("notice-run-{index}"),
                        "Open run",
                        cx,
                        move |this, _, cx| this.open_workspace_run(run_id, cx),
                    ));
                }
                if let Some(id) = notice.task {
                    actions = actions.child(self.control_button(
                        format!("notice-open-{index}"),
                        if notice.pending {
                            "Review"
                        } else {
                            "Open task"
                        },
                        cx,
                        move |this, _, cx| this.open_team_activity_task(id, cx),
                    ));
                }
                if let Some(record @ ControlRecord::Artifact(_)) = notice.record {
                    if let ControlRecord::Artifact(artifact) = &record {
                        let artifact = artifact.clone();
                        actions = actions.child(self.control_button(
                            format!("notice-preview-{index}"),
                            "Preview",
                            cx,
                            move |this, window, cx| {
                                this.open_document_preview(artifact.clone(), window, cx)
                            },
                        ));
                    }
                    actions = actions.child(self.control_button_tone(
                        format!("notice-document-{index}"),
                        "Save document",
                        ControlTone::Ghost,
                        cx,
                        move |this, _, cx| this.export_control_artifact(record.clone(), cx),
                    ));
                }
                let path = match notice.kind {
                    NoticeKind::Approval | NoticeKind::Decision => "icons/check.svg",
                    NoticeKind::Question => "icons/info.svg",
                    NoticeKind::Issue => "icons/alert.svg",
                    NoticeKind::Artifact => "icons/file.svg",
                    NoticeKind::Proposal => "icons/compose.svg",
                    _ => "icons/check.svg",
                };
                (
                    notice.title,
                    format!("{project} · {task} · {status} · {}", notice.detail),
                    path,
                )
            }
            Row::TeamFollowUp(followup) => {
                let status = match followup.status {
                    waku_client::teams::TeamFollowUpStatus::Queued => "Queued for lead",
                    waku_client::teams::TeamFollowUpStatus::Delivered => "Delivered to lead",
                    waku_client::teams::TeamFollowUpStatus::Canceled => "Canceled",
                };
                return div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_size(sp(12.0))
                            .text_color(theme.text_secondary)
                            .child(format!("Follow-up · {status}")),
                    )
                    .child(
                        div()
                            .mt(px(6.0))
                            .text_size(sp(13.0))
                            .text_color(theme.text)
                            .whitespace_normal()
                            .child(followup.message.content.clone()),
                    )
                    .into_any_element();
            }
            Row::Empty(message) => {
                return div()
                    .py(px(40.0))
                    .px(px(20.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .text_size(sp(14.0))
                    .text_color(theme.text_secondary)
                    .child(icon(
                        self.control_ui.page.unwrap_or(Page::Dashboard).icon(),
                        28.0,
                        theme.text_tertiary,
                    ))
                    .child(message)
                    .into_any_element();
            }
            Row::Task(id) => {
                let Some(session) = self.state.sessions.iter().find(|s| s.id == id) else {
                    return div().into_any_element();
                };
                actions = actions.child(self.control_button(
                    format!("task-open-{id}"),
                    if session.status == SessionStatus::Waiting {
                        "Review"
                    } else {
                        "Open"
                    },
                    cx,
                    move |this, _, cx| this.select_session(id, cx),
                ));
                let status = match session.status {
                    SessionStatus::Idle => "Idle",
                    SessionStatus::Connecting => "Starting",
                    SessionStatus::Working => "Working",
                    SessionStatus::Waiting => "Needs decision",
                    SessionStatus::Background => "Background",
                    SessionStatus::Failed => "Failed",
                };
                mark = Some(session.provider);
                pill = Some(match session.status {
                    SessionStatus::Waiting => {
                        status_pill("icons/alert.svg", status, theme.accent, theme.accent_soft)
                    }
                    SessionStatus::Failed => {
                        status_pill("icons/x.svg", status, theme.danger, theme.danger_soft)
                    }
                    SessionStatus::Working | SessionStatus::Connecting => status_pill(
                        "icons/loader-circle.svg",
                        status,
                        theme.text_secondary,
                        theme.overlay,
                    ),
                    _ => status_pill(
                        "icons/check.svg",
                        status,
                        theme.text_secondary,
                        theme.overlay,
                    ),
                });
                actions = actions.child(
                    self.control_button_tone(
                        format!("remove-task-{id}"),
                        "",
                        ControlTone::Ghost,
                        cx,
                        move |this, window, cx| this.request_remove_session(id, window, cx),
                    )
                    .size(px(32.0))
                    .p_0()
                    .justify_center()
                    .tooltip(Tooltip::text("Remove chat"))
                    .child(icon("icons/trash.svg", 14.0, theme.text_secondary)),
                );
                (
                    session.title.clone(),
                    session.provider.display_name().to_string(),
                    "icons/compose.svg",
                )
            }
            Row::Project(id) => {
                let Some(project) = self.state.projects.iter().find(|p| p.id == id) else {
                    return div().into_any_element();
                };
                actions = actions.child(self.control_button(
                    format!("project-open-{id}"),
                    "New task",
                    cx,
                    move |this, _, cx| {
                        this.control_ui.page = None;
                        this.select_project(id, cx);
                    },
                ));
                actions = actions.child(
                    self.control_button_tone(
                        format!("remove-project-{id}"),
                        "Remove",
                        ControlTone::Ghost,
                        cx,
                        move |this, window, cx| this.request_remove_project(id, window, cx),
                    )
                    .child(icon("icons/trash.svg", 14.0, theme.text_secondary)),
                );
                (
                    project.name.clone(),
                    project.path.display().to_string(),
                    "icons/folder.svg",
                )
            }
            Row::Account(toolkit, id, status) => {
                if status == "ACTIVE" {
                    let account_id = id.clone();
                    actions = actions.child(self.control_button(
                        format!("disconnect-account-{id}"),
                        "Disconnect",
                        cx,
                        move |this, _, cx| this.disconnect_composio_app(account_id.clone(), cx),
                    ));
                } else if let Some(config) = self
                    .control_ui
                    .app_configs
                    .iter()
                    .find(|c| c.toolkit == toolkit && !c.id.starts_with("unavailable:"))
                {
                    let config_id = config.id.clone();
                    actions = actions.child(self.control_button(
                        format!("reconnect-account-{id}"),
                        "Reconnect",
                        cx,
                        move |this, _, cx| this.connect_composio_app(config_id.clone(), cx),
                    ));
                }
                (
                    app_name(&toolkit),
                    format!("{status} · {id}"),
                    "icons/package.svg",
                )
            }
            Row::Record(ControlRecord::Workflow(workflow)) => {
                return self.render_workflow_board(&workflow, cx);
            }
            Row::Record(ControlRecord::Routine(routine)) => {
                return self.render_routine_row(&routine, cx);
            }
            Row::Record(record) => {
                let id = record.id();
                let name = record.name().to_owned();
                let edit = record.clone();
                let run = record.clone();
                let (detail, icon_path) = match &record {
                    ControlRecord::Agent(agent) => (
                        format!(
                            "{} · {} · {}",
                            agent.expertise,
                            agent.provider.display_name(),
                            agent.execution.environment.label()
                        ),
                        "icons/bot.svg",
                    ),
                    ControlRecord::Team(team) => (
                        format!("{} agents · {}", team.members.len(), team.objective),
                        "icons/fork.svg",
                    ),
                    ControlRecord::Workflow(workflow) => (
                        format!("{} stages · {}", workflow.stages.len(), workflow.prompt),
                        "icons/git-branch.svg",
                    ),
                    ControlRecord::Routine(routine) => (
                        format!(
                            "{}{}",
                            routine_ui::schedule_label(
                                routine.interval_minutes,
                                routine.calendar.as_ref()
                            ),
                            routine
                                .last_error
                                .as_ref()
                                .map(|e| format!(" · {e}"))
                                .unwrap_or_else(|| if routine.next_run > 0 {
                                    format!(
                                        " · next {}",
                                        automation_ui::next_fire(routine.next_run)
                                    )
                                } else {
                                    String::new()
                                })
                        ),
                        "icons/rotate-cw.svg",
                    ),
                    ControlRecord::Artifact(artifact) => {
                        let detail = match &artifact.evidence {
                            Some(evidence) => format!(
                                "{} · {} bytes · {}",
                                artifact.format.to_uppercase(),
                                evidence.bytes,
                                match evidence.producer.origin {
                                    ArtifactOrigin::AgentGenerated => "Generated by agent",
                                    ArtifactOrigin::AgentEdit => "Captured agent edit",
                                    ArtifactOrigin::TeamAssignment => "Generated by team",
                                }
                            ),
                            None => format!(
                                "{} · Legacy document · integrity unavailable",
                                artifact.format.to_uppercase()
                            ),
                        };
                        (detail, "icons/file.svg")
                    }
                    ControlRecord::Action(action) => (action.detail.clone(), "icons/check.svg"),
                };
                match &record {
                    ControlRecord::Agent(agent) => mark = Some(agent.provider),
                    ControlRecord::Team(team) => {
                        // The budget a run will be held to, visible without
                        // opening the editor.
                        pill = team
                            .limits
                            .as_ref()
                            .and_then(|limits| limits.max_tokens)
                            .map(|tokens| {
                                status_pill(
                                    "icons/gauge.svg",
                                    format!(
                                        "{} token budget",
                                        super::usage_page::format_tokens_compact(tokens as f64)
                                    ),
                                    theme.text_secondary,
                                    theme.overlay,
                                )
                            });
                    }
                    _ => {}
                }
                if let ControlRecord::Team(team) = &record {
                    let id = team.id;
                    actions = actions.child(self.control_button_tone(
                        format!("team-runs-{id}"),
                        "Runs",
                        ControlTone::Ghost,
                        cx,
                        move |this, _, cx| {
                            this.control_ui.runs_team = Some(id);
                            this.control_ui.runs_tab = true;
                            this.clear_team_recovery();
                            this.control_ui.selected_run = None;
                            this.control_ui.team_run = None;
                            this.control_ui.runs_after = None;
                            this.control_ui.runs_previous.clear();
                            this.refresh_team_activity(true, cx);
                            cx.notify();
                        },
                    ));
                }
                if let ControlRecord::Artifact(artifact) = &record {
                    let artifact = artifact.clone();
                    actions = actions.child(self.control_button(
                        format!("document-preview-{id}"),
                        "Preview",
                        cx,
                        move |this, window, cx| {
                            this.open_document_preview(artifact.clone(), window, cx)
                        },
                    ));
                    actions = actions.child(self.control_button_tone(
                        format!("document-export-{id}"),
                        "Save document",
                        ControlTone::Ghost,
                        cx,
                        move |this, _, cx| this.export_control_artifact(run.clone(), cx),
                    ));
                } else {
                    actions = actions.child(self.control_button(
                        format!("record-run-{id}"),
                        "New task",
                        cx,
                        move |this, _, cx| this.prepare_record_task(run.clone(), cx),
                    ));
                    actions = actions.child(self.control_button_tone(
                        format!("record-edit-{id}"),
                        "Edit",
                        ControlTone::Ghost,
                        cx,
                        move |this, window, cx| {
                            this.edit_control_record(edit.clone(), cx);
                            this.control_ui.name.read(cx).focus().focus(window, cx);
                        },
                    ));
                }
                (name, detail, icon_path)
            }
        };
        let avatar = if let Some(toolkit) = &app_toolkit {
            avatar_tile(36.0, theme.raised, theme.border)
                .child(self.app_mark(toolkit, 26.0, &theme, cx))
        } else if let Some(provider) = mark {
            avatar_tile(36.0, theme.raised, theme.border).child(provider_mark(
                &theme,
                provider,
                18.0,
                provider_color(&theme, provider),
            ))
        } else {
            avatar_tile(36.0, theme.accent_soft, gpui::transparent_black()).child(icon(
                icon_path,
                16.0,
                theme.accent,
            ))
        };
        body = body
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(sp(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text)
                                    .truncate()
                                    .child(title),
                            )
                            .children(pill),
                    )
                    .child(
                        div()
                            .text_size(sp(12.5))
                            .text_color(theme.text_secondary)
                            .truncate()
                            .child(detail),
                    ),
            )
            .child(actions);
        div()
            .id(SharedString::from(format!("control-row-{index}")))
            .child(body.hover(|style| style.border_color(theme.border_strong)))
            .into_any_element()
    }
    fn render_control_form(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let kind = self.control_ui.form.unwrap();
        let mut form = div()
            .id("workspace-definition-fields")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0));
        let reports_to = self
            .control_ui
            .pending_report
            .as_ref()
            .filter(|_| kind == FormKind::Agent)
            .map(|pending| {
                let name_of = |id: Uuid| {
                    self.control_ui
                        .snapshot
                        .records
                        .iter()
                        .find_map(|r| match r {
                            ControlRecord::Agent(a) if a.id == id => Some(a.name.clone()),
                            ControlRecord::Team(t) if t.id == id => Some(t.name.clone()),
                            _ => None,
                        })
                };
                let parent = name_of(pending.parent).unwrap_or_default();
                match pending.team.and_then(name_of) {
                    Some(team) => format!("Reports to {parent} in {team}"),
                    None => format!("Reports to {parent} in a new team they lead"),
                }
            });
        form = form
            .child(
                div()
                    .text_size(sp(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(match kind {
                        FormKind::Agent if reports_to.is_some() => "New subagent",
                        FormKind::Agent => "Agent",
                        FormKind::Team => "Team",
                        FormKind::Workflow => "Workflow",
                        FormKind::Routine => "Routine",
                    }),
            )
            .when_some(reports_to, |form, line| {
                form.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(10.0))
                        .bg(theme.accent_soft)
                        .text_size(sp(12.5))
                        .text_color(theme.text)
                        .child(icon("icons/fork.svg", 13.0, theme.accent))
                        .child(line),
                )
            })
            .child(control_field(
                "Name",
                self.control_ui.name.clone(),
                "control-name",
            ));
        if kind == FormKind::Agent {
            form = form.child(control_field(
                "Expertise",
                self.control_ui.expertise.clone(),
                "control-expertise",
            ));
        }
        form = form
            .child(
                div()
                    .text_size(sp(12.5))
                    .child(if kind == FormKind::Workflow {
                        "Describe the workflow"
                    } else {
                        "Instructions"
                    }),
            )
            .child(
                // The whole box is the field: a click below the last line
                // still puts the caret in the instructions.
                div()
                    .id("control-instructions-box")
                    .h(px(120.0))
                    .flex_shrink_0()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.inset)
                    .overflow_hidden()
                    .cursor_text()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.control_ui
                            .instructions
                            .read(cx)
                            .focus()
                            .focus(window, cx);
                    }))
                    .child(self.control_ui.instructions.clone()),
            );
        if kind == FormKind::Agent {
            let weak = cx.entity().downgrade();
            let provider = self.control_ui.provider;
            let menu = self.menu_handle("control-provider-menu", cx);
            form = form
                .child(div().text_size(sp(12.5)).child("Harness"))
                .child(dropdown_menu(
                    form_select("control-provider", provider.display_name(), &theme),
                    "control-provider-menu",
                    &menu,
                    MenuAlign::BelowLeft,
                    move |_| {
                        ProviderKind::ALL
                            .into_iter()
                            .map(|kind| {
                                let weak = weak.clone();
                                MenuItem::new(kind.display_name(), move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        if this.control_ui.provider != kind {
                                            this.control_ui
                                                .model
                                                .update(cx, |input, cx| input.set_content("", cx));
                                            this.control_ui.account = None;
                                        }
                                        this.control_ui.provider = kind;
                                        this.request_provider_model_discovery(kind);
                                        cx.notify();
                                    });
                                })
                                .selected(kind == provider)
                            })
                            .collect()
                    },
                ));
        }
        let accounts = self.accounts_for(self.control_ui.provider);
        if kind == FormKind::Agent && (accounts.len() > 1 || self.control_ui.account.is_some()) {
            let selected = self.control_ui.account;
            let weak = cx.entity().downgrade();
            let menu = self.menu_handle("control-account-menu", cx);
            let label = self.account_label(self.control_ui.provider, selected);
            form = form
                .child(div().text_size(sp(12.5)).child(tr!("accounts.account")))
                .child(dropdown_menu(
                    form_select("control-account", label, &theme),
                    "control-account-menu",
                    &menu,
                    MenuAlign::BelowLeft,
                    move |_| {
                        accounts
                            .iter()
                            .map(|account| {
                                let weak = weak.clone();
                                let id = account.id;
                                MenuItem::new(
                                    super::accounts::account_choice(account),
                                    move |_, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.control_ui.account = id;
                                            cx.notify();
                                        });
                                    },
                                )
                                .selected(id == selected)
                            })
                            .collect()
                    },
                ));
        }
        if kind == FormKind::Agent {
            let provider = self.control_ui.provider;
            let selected_model = self.control_ui.model.read(cx).content().trim().to_owned();
            let model_label = self
                .provider_probe(provider)
                .and_then(|probe| {
                    // Saved agents hold the exact model; prefer the row that
                    // names it over the harness's own "default" row.
                    let models = &probe.models;
                    let exact = |model: &&ProviderModel| model.exact_id() == selected_model;
                    models
                        .iter()
                        .find(|model| model.id == selected_model)
                        .or_else(|| models.iter().find(|m| exact(m) && !m.is_default))
                        .or_else(|| models.iter().find(exact))
                })
                .map(|model| model.name.clone())
                .unwrap_or_else(|| {
                    if selected_model.is_empty() {
                        "Harness default".to_owned()
                    } else {
                        selected_model.clone()
                    }
                });
            let weak_models = cx.entity().downgrade();
            let model_menu = self.menu_handle("control-model-menu", cx);
            let environment = self.control_ui.execution.environment;
            let weak = cx.entity().downgrade();
            let menu = self.menu_handle("control-environment-menu", cx);
            form = form
                .child(div().text_size(sp(12.5)).child("Model"))
                .child(dropdown_menu(
                    form_select("control-model", model_label, &theme),
                    "control-model-menu",
                    &model_menu,
                    MenuAlign::BelowLeft,
                    move |cx| {
                        let models = weak_models
                            .upgrade()
                            .and_then(|entity| {
                                entity
                                    .read(cx)
                                    .provider_probe(provider)
                                    .map(|probe| probe.models.clone())
                            })
                            .unwrap_or_default();
                        std::iter::once((String::new(), "Harness default".to_owned()))
                            .chain(models.into_iter().map(|model| (model.id, model.name)))
                            .map(|(id, name)| {
                                let weak = weak_models.clone();
                                let selected = id == selected_model;
                                MenuItem::new(name, move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.control_ui.model.update(cx, |input, cx| {
                                            input.set_content(id.clone(), cx)
                                        });
                                        cx.notify();
                                    });
                                })
                                .selected(selected)
                            })
                            .collect()
                    },
                ))
                .child(control_field(
                    "Expected output",
                    self.control_ui.expected_output.clone(),
                    "control-output",
                ))
                .child(div().text_size(sp(12.5)).child("Execution environment"))
                .child(dropdown_menu(
                    form_select("control-environment", environment.label(), &theme),
                    "control-environment-menu",
                    &menu,
                    MenuAlign::BelowLeft,
                    move |_| {
                        [
                            ExecutionEnvironment::Local,
                            ExecutionEnvironment::NebiusSandbox,
                        ]
                        .into_iter()
                        .map(|value| {
                            let weak = weak.clone();
                            MenuItem::new(value.label(), move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.control_ui.execution.environment = value;
                                    // Default to the image Ion built in the user's project.
                                    if value == ExecutionEnvironment::NebiusSandbox
                                        && this
                                            .control_ui
                                            .sandbox_target
                                            .read(cx)
                                            .content()
                                            .trim()
                                            .is_empty()
                                    {
                                        if let Some(target) = this.cloud_ui.personal_sandbox.clone()
                                        {
                                            this.control_ui
                                                .sandbox_target
                                                .update(cx, |input, cx| {
                                                    input.set_content(target, cx)
                                                });
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .selected(value == environment)
                        })
                        .collect()
                    },
                ))
                .child(control_field(
                    "Maximum parallel tasks",
                    self.control_ui.concurrency.clone(),
                    "control-concurrency",
                ));
            if environment == ExecutionEnvironment::NebiusSandbox {
                let targets: Vec<_> = self
                    .cloud_ui
                    .sandbox_targets
                    .iter()
                    .filter(|(_, _, providers)| providers.contains(&self.control_ui.provider))
                    .map(|(id, label, _)| (id.clone(), label.clone()))
                    .collect();
                if !targets.is_empty() {
                    let current = self
                        .control_ui
                        .sandbox_target
                        .read(cx)
                        .content()
                        .trim()
                        .to_owned();
                    let label = targets
                        .iter()
                        .find(|(id, _)| id == &current)
                        .map(|(_, label)| label.clone())
                        .unwrap_or_else(|| "Choose sandbox".into());
                    let menu = self.menu_handle("control-managed-sandbox-menu", cx);
                    let weak = cx.entity().downgrade();
                    form = form.child(dropdown_menu(
                        form_select("control-managed-sandbox", label, &theme),
                        "control-managed-sandbox-menu",
                        &menu,
                        MenuAlign::BelowLeft,
                        move |_| {
                            targets
                                .iter()
                                .map(|(id, label)| {
                                    let id = id.clone();
                                    let active = id == current;
                                    let weak = weak.clone();
                                    MenuItem::new(label.clone(), move |_, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.control_ui
                                                .sandbox_target
                                                .update(cx, |input, cx| {
                                                    input.set_content(id.clone(), cx)
                                                });
                                            cx.notify();
                                        });
                                    })
                                    .selected(active)
                                })
                                .collect()
                        },
                    ));
                } else if let Some(reason) = &self.cloud_ui.sandbox_reason {
                    form = form.child(
                        div()
                            .text_size(sp(12.5))
                            .text_color(theme.text_secondary)
                            .child(reason.clone()),
                    );
                }
                form=form.child(control_field("Sandbox target",self.control_ui.sandbox_target.clone(),"control-sandbox-target"))
                    .child(div().text_size(sp(12.5)).text_color(theme.text_secondary).child(if self.control_ui.execution.local_fallback {
                        "If the sandbox cannot start, use the same harness locally when its access and requirements can be satisfied."
                    } else {"Local fallback is disabled for this saved profile."}));
            }
            let access = self.control_ui.access.clone();
            form = form.child(div().text_size(sp(12.5)).child("Team task access"));
            let mut grants = div()
                .flex_shrink_0()
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border_strong)
                .bg(theme.inset)
                .flex()
                .flex_col();
            for (index, label, enabled) in [
                (0, "Read workspace", access.workspace_read),
                (1, "Edit workspace", access.workspace_write),
                (2, "Run commands", access.shell),
                (3, "Network", access.network),
            ] {
                let switch = crate::ui::toggle_switch(
                    format!("control-access-{index}"),
                    enabled,
                    false,
                    theme,
                    cx,
                    move |this, _, cx| {
                        let access = &mut this.control_ui.access;
                        match index {
                            0 => {
                                access.workspace_read = !access.workspace_read;
                                if !access.workspace_read {
                                    access.workspace_write = false;
                                }
                            }
                            1 => {
                                access.workspace_write = !access.workspace_write;
                                if access.workspace_write {
                                    access.workspace_read = true;
                                }
                            }
                            2 => access.shell = !access.shell,
                            _ => access.network = !access.network,
                        }
                        cx.notify();
                    },
                );
                grants = grants.child(
                    div()
                        .h(px(40.0))
                        .px(px(12.0))
                        .flex()
                        .items_center()
                        .when(index > 0, |row| row.border_t_1().border_color(theme.border))
                        .child(
                            div()
                                .flex_1()
                                .text_size(sp(13.0))
                                .text_color(theme.text)
                                .child(label),
                        )
                        .child(switch),
                );
            }
            form = form.child(grants);
        }
        if kind == FormKind::Agent {
            form = form.child(self.render_agent_app_grants(cx));
        }
        if matches!(kind, FormKind::Workflow | FormKind::Routine) {
            let weak = cx.entity().downgrade();
            let projects = self.state.projects.clone();
            let selected = self.control_ui.project;
            let label = projects
                .iter()
                .find(|p| Some(p.id) == selected)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Choose project".into());
            let menu = self.menu_handle("control-project-menu", cx);
            form = form
                .child(div().text_size(sp(12.5)).child("Project"))
                .child(dropdown_menu(
                    form_select("control-project", label, &theme),
                    "control-project-menu",
                    &menu,
                    MenuAlign::BelowLeft,
                    move |_| {
                        projects
                            .iter()
                            .map(|p| {
                                let weak = weak.clone();
                                let id = p.id;
                                MenuItem::new(p.name.clone(), move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.control_ui.project = Some(id);
                                        cx.notify();
                                    });
                                })
                                .selected(Some(id) == selected)
                            })
                            .collect()
                    },
                ));
        }
        if kind == FormKind::Routine {
            form = form
                .child(self.render_routine_target(cx))
                .child(self.render_routine_schedule(cx));
        }
        if kind == FormKind::Team {
            form = form.child(self.render_team_limit_inputs(cx));
            form = form.child(self.render_team_graph(self.control_ui.team_graph.clone(), cx));
            form = form.child(self.render_team_graph_selection(cx));
            form = form.child(
                div()
                    .text_size(sp(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Hierarchy"),
            );
            let agents = self
                .control_ui
                .snapshot
                .records
                .iter()
                .filter_map(|r| {
                    if let ControlRecord::Agent(a) = r {
                        Some(a.clone())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            for agent in &agents {
                let id = agent.id;
                let member = self.control_ui.members.iter().find(|m| m.agent_id == id);
                let included = member.is_some();
                let parent = member.and_then(|m| m.parent_id);
                let label = if included {
                    format!("Remove {}", agent.name)
                } else {
                    format!("Add {}", agent.name)
                };
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.control_button(
                        format!("team-member-{id}"),
                        label,
                        cx,
                        move |this, _, cx| {
                            this.toggle_team_member(id, cx);
                        },
                    ));
                if included {
                    let parents = agents
                        .iter()
                        .filter(|a| self.team_parent_allowed(id, a.id))
                        .cloned()
                        .collect::<Vec<_>>();
                    let weak = cx.entity().downgrade();
                    let menu =
                        self.menu_handle(SharedString::from(format!("parent-menu-{id}")), cx);
                    let label = parent
                        .map(|id| {
                            format!(
                                "Reports to {}",
                                agents
                                    .iter()
                                    .find(|a| a.id == id)
                                    .map(|a| a.name.as_str())
                                    .unwrap_or("unavailable agent")
                            )
                        })
                        .unwrap_or_else(|| "Team lead".into());
                    row = row.child(dropdown_menu(
                        self.control_button(format!("parent-{id}"), label, cx, |_, _, _| {}),
                        SharedString::from(format!("parent-menu-{id}")),
                        &menu,
                        MenuAlign::BelowLeft,
                        move |_| {
                            let mut options = vec![(None, "Team lead".to_owned())];
                            options.extend(parents.iter().map(|a| (Some(a.id), a.name.clone())));
                            options
                                .into_iter()
                                .map(|(parent, label)| {
                                    let weak = weak.clone();
                                    MenuItem::new(label, move |_, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.set_team_parent(id, parent, cx);
                                        });
                                    })
                                })
                                .collect()
                        },
                    ));
                }
                form = form.child(row);
            }
            if self.control_ui.team_graph.has_unavailable_agents() {
                form = form.child(self.control_button(
                    "team-remove-unavailable",
                    "Remove unavailable agents",
                    cx,
                    |this, _, cx| {
                        if !this.control_ui.snapshot_loaded {
                            this.control_ui.error =
                                Some("Refresh teams before removing unavailable agents.".into());
                            cx.notify();
                            return;
                        }
                        // Resolve against the current in-memory snapshot, not stale button captures.
                        let available: HashSet<_> = this
                            .control_ui
                            .snapshot
                            .records
                            .iter()
                            .filter_map(|record| {
                                if let ControlRecord::Agent(agent) = record {
                                    Some(agent.id)
                                } else {
                                    None
                                }
                            })
                            .collect();
                        let missing: Vec<_> = this
                            .control_ui
                            .members
                            .iter()
                            .filter(|m| !available.contains(&m.agent_id))
                            .map(|m| m.agent_id)
                            .collect();
                        for id in missing {
                            this.toggle_team_member(id, cx);
                        }
                    },
                ));
            }
        }
        if kind == FormKind::Workflow {
            form = form.child(self.control_button_icon(
                "generate-workflow",
                "icons/sparkle.svg",
                if self.control_ui.busy && self.control_ui.generating {
                    "Generating with Nemotron…"
                } else {
                    "Generate stages with Nemotron"
                },
                ControlTone::Secondary,
                cx,
                |this, _, cx| {
                    if let Some(project_id) = this.control_ui.project {
                        let prompt = this.control_ui.instructions.read(cx).content().to_owned();
                        this.control_request(Rpc::GenerateWorkflow { project_id, prompt }, cx);
                    } else {
                        this.control_ui.error = Some("Choose a project first.".into());
                        cx.notify();
                    }
                },
            ));
            form = form.child(self.render_team_limit_inputs(cx));
            for (i, (title, instructions, gate, ..)) in self.control_ui.stages.iter().enumerate() {
                let gate = *gate;
                form = form.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(self.render_stage_action(i, cx))
                        .child(self.render_workflow_route(i, cx))
                        .child(control_field(
                            "Stage",
                            title.clone(),
                            SharedString::from(format!("stage-title-{i}")),
                        ))
                        .child(control_field(
                            "Instructions",
                            instructions.clone(),
                            SharedString::from(format!("stage-instructions-{i}")),
                        ))
                        .child(
                            toggle_row(
                                SharedString::from(format!("stage-gate-{i}")),
                                "Your approval before this stage starts",
                                gate,
                                theme,
                                cx,
                                move |this, _, cx| {
                                    this.control_ui.stages[i].2 = !gate;
                                    cx.notify();
                                },
                            )
                            .child(
                                crate::ui::icon_button(
                                    SharedString::from(format!("stage-up-{i}")),
                                    "icons/arrow-up.svg",
                                    theme,
                                )
                                .tooltip(Tooltip::text("Move up"))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if i > 0 {
                                            this.move_workflow_stage(i, i - 1, cx);
                                        }
                                    },
                                )),
                            )
                            .child(
                                crate::ui::icon_button(
                                    SharedString::from(format!("stage-down-{i}")),
                                    "icons/arrow-down.svg",
                                    theme,
                                )
                                .tooltip(Tooltip::text("Move down"))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.move_workflow_stage(i, i + 1, cx),
                                )),
                            )
                            .child(
                                crate::ui::icon_button(
                                    SharedString::from(format!("stage-remove-{i}")),
                                    "icons/trash.svg",
                                    theme,
                                )
                                .tooltip(Tooltip::text("Remove stage"))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.remove_workflow_stage(i, cx);
                                    },
                                )),
                            ),
                        ),
                );
            }
            form = form.child(self.control_button(
                "add-workflow-stage",
                "Add stage",
                cx,
                |this, window, cx| {
                    this.add_control_stage(String::new(), String::new(), false, window, cx)
                },
            ));
        }
        let error = self.control_ui.error.clone().map(|error| {
            div()
                .flex_shrink_0()
                .mx(px(20.0))
                .mb(px(-8.0))
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(10.0))
                .bg(theme.danger_soft)
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(sp(12.5))
                .text_color(theme.danger)
                .child(icon("icons/alert.svg", 13.0, theme.danger))
                .child(div().flex_1().min_w_0().whitespace_normal().child(error))
        });
        let footer = div()
            .flex()
            .flex_shrink_0()
            .p(px(20.0))
            .border_t_1()
            .border_color(theme.border)
            .gap(px(8.0))
            .child(
                div().flex_1().min_w_0().child(
                    self.control_button(
                        "save-control-definition",
                        if self.control_ui.busy && !self.control_ui.generating {
                            "Saving…"
                        } else {
                            "Save"
                        },
                        cx,
                        |this, _, cx| this.save_control_form(cx),
                    )
                    .w_full()
                    .justify_center(),
                ),
            )
            .child(
                div().flex_1().min_w_0().child(
                    self.control_button("cancel-control-editor", "Close", cx, |this, _, cx| {
                        this.control_ui.editor_generation += 1;
                        this.control_ui.form = None;
                        this.control_ui.pending_report = None;
                        cx.notify();
                    })
                    .w_full()
                    .justify_center(),
                ),
            );
        // A menu may extend beyond the sheet. Its own outside handler gets
        // the first dismissal, without also discarding the editor beneath it.
        let menu_open = self.menus.borrow().values().any(|menu| menu.is_open());
        div()
            .id("workspace-definition-editor")
            .when(
                f32::from(window.viewport_size().width)
                    - self.sidebar_rendered_width
                    - self.right_panel_rendered_width
                    < 900.0,
                |sheet| sheet.w_full(),
            )
            .when(
                f32::from(window.viewport_size().width)
                    - self.sidebar_rendered_width
                    - self.right_panel_rendered_width
                    >= 900.0,
                |sheet| sheet.w(px(420.0)),
            )
            .min_w(px(280.0))
            .h_full()
            .flex()
            .flex_col()
            .rounded(px(12.0))
            .bg(theme.raised)
            .overflow_hidden()
            .on_mouse_down_out(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                // On the org chart a click outside is usually a pan or the next
                // agent to open, so the editor stays until it is closed.
                let org_chart = this.control_ui.page == Some(Page::Teams)
                    && !this.control_ui.runs_tab
                    && !this.control_ui.team_list;
                if !menu_open && !org_chart && event.button == MouseButton::Left {
                    this.control_ui.editor_generation += 1;
                    this.control_ui.form = None;
                    this.control_ui.pending_report = None;
                    cx.notify();
                }
            }))
            .child(form)
            .children(error)
            .child(footer)
            .into_any_element()
    }
}
/// A dropdown trigger shaped like a comfortable text field, so a form's
/// selects and inputs read as one set.
fn form_select(
    id: impl Into<SharedString>,
    value: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let theme = *theme;
    div()
        .id(id.into())
        .w_full()
        .h(px(42.0))
        .flex_none()
        .px(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border_strong)
        .bg(theme.inset)
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_default()
        .hover(move |style| style.border_color(theme.text_tertiary))
        .text_size(sp(14.0))
        .text_color(theme.text)
        .child(div().flex_1().min_w_0().truncate().child(value.into()))
        .child(icon("icons/chevron-down.svg", 12.0, theme.text_tertiary))
}

fn control_field(
    label: &'static str,
    input: Entity<TextInput>,
    id: impl Into<SharedString>,
) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(div().text_size(sp(12.5)).child(label))
        .child(TextField::new(id.into(), input).comfortable().w_full())
}
