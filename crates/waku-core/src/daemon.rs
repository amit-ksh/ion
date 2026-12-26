//! Provider backend and driver-event wire translation for `waku-daemon`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::{
    Backend, Command, EventSink, Request, ResponsePayload, WireDriverEvent, WorkspaceOperation,
    WorkspaceResult,
};
use anyhow::{Context as _, anyhow, bail};
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::attachments::AttachmentStore;
use crate::computer_use::{ComputerTarget, ComputerUsePhase, ComputerUseState};
use crate::driver::{self, DriverHandle, DriverStartOptions, SessionOptions};
use crate::model::{
    ActivityKind, AgentSession, Checkpoint, CheckpointStatus, DriverEvent, PermissionOption,
    Project, ProviderKind, ProviderResumeCursor, SessionStatus,
};
use crate::persistence::{ComposerDraftStore, PersistedState, StateStore};
use crate::settings::DaemonSettingsStore;
use waku_protocol::provider_session::{ProviderSessionFork, ProviderSessionForkRequest};

/// How many fully hydrated transcripts the daemon keeps resident.
///
/// Hydration is a cache: consumers reload a released session from the store on
/// demand. Without a cap, a daemon that lives for days adopts the transcript
/// of every session its clients have touched — SaveTaskState pushes, hydrate
/// requests, forks, checkpoints — and resident memory grows without bound.
const RESIDENT_TRANSCRIPT_WINDOW: usize = 24;

/// Releases resident transcripts beyond the recency window after a save.
/// `pinned` names sessions with live runtimes; dirty sessions are skipped
/// inside [`PersistedState::trim_idle_transcripts`] because they hold unsaved
/// work.
fn trim_resident_transcripts(state: &mut PersistedState, pinned: &HashSet<Uuid>) {
    state.trim_idle_transcripts(pinned, RESIDENT_TRANSCRIPT_WINDOW);
}

pub struct WakuBackend {
    sessions: crate::team_runtime::HarnessSessions,
    terminals: Mutex<HashMap<Uuid, (Uuid, crate::terminal::DaemonTerminal)>>,
    #[cfg(all(test, unix))]
    terminal_shell: Option<alacritty_terminal::tty::Shell>,
    settings: Arc<DaemonSettingsStore>,
    task_store: Arc<StateStore>,
    task_state: Arc<Mutex<PersistedState>>,
    removed_session_ids: Arc<Mutex<HashSet<Uuid>>>,
    removed_project_ids: Mutex<HashSet<Uuid>>,
    composer_drafts: ComposerDraftStore,
    attachments: AttachmentStore,
    usage_scan_cache: Mutex<crate::usage_history::ScanCache>,
    account_sign_ins: crate::accounts::SignIns,
    checkpoint_capture_locks: Mutex<HashMap<(PathBuf, Uuid, usize), Arc<Mutex<()>>>>,
    usage_rates_dir: std::path::PathBuf,
    default_cwd: std::path::PathBuf,
    control: Arc<crate::control::ControlStore>,
    gateway_owner: Option<crate::gateway_owner::GatewayOwner>,
    teams: Arc<crate::teams::TeamCoordinator>,
    team_runtime: Arc<crate::team_runtime::TeamRuntime>,
    task_start_gates: Mutex<HashMap<Uuid, std::sync::Weak<Mutex<()>>>>,
    artifact_cleanup_gate: Mutex<()>,
}

impl WakuBackend {
    pub fn new(settings: DaemonSettingsStore, task_store: StateStore) -> anyhow::Result<Self> {
        crate::speech::cleanup_stale_recordings();
        let mut task_state = task_store
            .load()
            .context("could not load ion task database")?;
        migrate_projectless_state(&task_store, &mut task_state)?;
        let composer_drafts = ComposerDraftStore::for_state_path(task_store.path());
        let attachments = AttachmentStore::new(
            task_store
                .path()
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("attachments"),
        );
        let usage_rates_dir = task_store
            .path()
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .to_owned();
        let teams =
            crate::teams::TeamCoordinator::new(task_store.path().with_file_name("ion-control.db"));
        teams.reconcile_owner_restart(crate::model::unix_time())?;
        if let Err(error) =
            teams.materialize_pending(&task_store, &mut task_state, crate::model::unix_time())
        {
            eprintln!("Could not replay team child tasks: {error}");
        }
        let task_store = Arc::new(task_store);
        let task_state = Arc::new(Mutex::new(task_state));
        let settings = Arc::new(settings);
        let teams = Arc::new(teams);
        let removed_session_ids = Arc::new(Mutex::new(HashSet::new()));
        let team_runtime = crate::team_runtime::TeamRuntime::new(
            teams.clone(),
            task_store.clone(),
            task_state.clone(),
            settings.clone(),
            removed_session_ids.clone(),
        );
        Ok(Self {
            sessions: team_runtime.harness_sessions(),
            team_runtime,
            task_start_gates: Mutex::new(HashMap::new()),
            artifact_cleanup_gate: Mutex::new(()),
            teams,
            control: Arc::new(crate::control::ControlStore::new(
                task_store.path().with_file_name("ion-control.db"),
            )),
            gateway_owner: None,
            terminals: Mutex::new(HashMap::new()),
            #[cfg(all(test, unix))]
            terminal_shell: None,
            settings,
            task_store,
            task_state,
            removed_session_ids,
            removed_project_ids: Mutex::new(HashSet::new()),
            composer_drafts,
            attachments,
            usage_scan_cache: Mutex::new(HashMap::new()),
            account_sign_ins: crate::accounts::SignIns::default(),
            checkpoint_capture_locks: Mutex::new(HashMap::new()),
            usage_rates_dir,
            default_cwd: std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
        })
    }

    /// Explicit production opt-in: isolated backends/tests never contact a
    /// real user's gateway. A configured Linux file also serves gateway app actions.
    pub fn with_gateway_owner(mut self, pairing_file: Option<PathBuf>) -> anyhow::Result<Self> {
        let file_managed = pairing_file.is_some();
        if let Some(path) = pairing_file {
            crate::credentials::CredentialService::global().configure_gateway_pairing_file(path)?;
        }
        self.gateway_owner = Some(crate::gateway_owner::GatewayOwner::new(
            self.control.clone(),
            self.teams.clone(),
            self.task_state.clone(),
            self.task_store.clone(),
            &self.team_runtime,
            file_managed,
        ));
        Ok(self)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn with_terminal_shell(mut self, shell: alacritty_terminal::tty::Shell) -> Self {
        self.terminal_shell = Some(shell);
        self
    }

    fn team_integration_source(&self, run_id: Uuid) -> anyhow::Result<PathBuf> {
        let run = self.teams.snapshot(run_id)?;
        self.task_state
            .lock()
            .projects
            .iter()
            .find(|p| p.id == run.project_id)
            .map(|p| p.path.clone())
            .context("Original team project no longer exists")
    }

    fn task_start_gate(&self, task: Uuid) -> Arc<Mutex<()>> {
        let mut gates = self.task_start_gates.lock();
        gates.retain(|_, gate| gate.strong_count() > 0);
        if let Some(gate) = gates.get(&task).and_then(std::sync::Weak::upgrade) {
            return gate;
        }
        let gate = Arc::new(Mutex::new(()));
        gates.insert(task, Arc::downgrade(&gate));
        gate
    }

    fn open_terminal(
        &self,
        cwd: &Path,
        cols: u16,
        rows: u16,
        events: EventSink,
    ) -> anyhow::Result<crate::terminal::DaemonTerminal> {
        #[cfg(all(test, unix))]
        if let Some(shell) = &self.terminal_shell {
            return crate::terminal::DaemonTerminal::open_with_shell(
                cwd,
                cols,
                rows,
                events,
                shell.clone(),
            );
        }
        ensure_shell_environment();
        crate::terminal::DaemonTerminal::open(cwd, cols, rows, events)
    }

    /// Capture and persist one ending checkpoint exactly once per daemon.
    /// Desktop and Web may observe the same turn completion concurrently; a
    /// per-turn lock prevents both clients from running the expensive Git
    /// snapshot while leaving unrelated tasks independent.
    fn capture_turn_checkpoint(
        &self,
        cwd: PathBuf,
        session_id: Uuid,
        turn_count: usize,
    ) -> anyhow::Result<Checkpoint> {
        let key = (cwd.clone(), session_id, turn_count);
        let capture_lock = self
            .checkpoint_capture_locks
            .lock()
            .entry(key)
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone();
        let _capture = capture_lock.lock();

        {
            let mut state = self.task_state.lock();
            if let Some(index) = state
                .sessions
                .iter()
                .position(|session| session.id == session_id)
            {
                self.task_store.hydrate(&mut state.sessions[index])?;
                if let Some(checkpoint) = state.sessions[index]
                    .turns
                    .iter()
                    .find(|turn| turn.turn_count == turn_count)
                    .and_then(|turn| turn.checkpoint.as_ref())
                    .filter(|checkpoint| {
                        matches!(
                            checkpoint.status,
                            CheckpointStatus::Ready | CheckpointStatus::Unavailable
                        )
                    })
                {
                    return Ok(checkpoint.clone());
                }
            }
        }

        let checkpoint = crate::checkpoint::capture_turn(&cwd, session_id, turn_count)?;
        let mut state = self.task_state.lock();
        if let Some(index) = state
            .sessions
            .iter()
            .position(|session| session.id == session_id)
        {
            self.task_store.hydrate(&mut state.sessions[index])?;
            if let Some(turn) = state.sessions[index]
                .turns
                .iter_mut()
                .find(|turn| turn.turn_count == turn_count)
            {
                turn.checkpoint = Some(checkpoint.clone());
                state.mark_session_dirty(session_id);
                self.task_store.save(&mut state)?;
            }
        }
        Ok(checkpoint)
    }
}

/// Storage-layout migrations belong to the daemon because both the database
/// rows and the directories name paths on its host. Persist after each move
/// so a later failure cannot leave an earlier project pointing at its old
/// location in SQLite.
fn migrate_projectless_state(
    task_store: &StateStore,
    task_state: &mut PersistedState,
) -> anyhow::Result<()> {
    let indices = task_state
        .projects
        .iter()
        .enumerate()
        .filter_map(|(index, project)| {
            crate::projectless::needs_migration(&project.path).then_some(index)
        })
        .collect::<Vec<_>>();
    for index in indices {
        let old_path = task_state.projects[index].path.clone();
        let workspace = crate::projectless::migrate_workspace(&old_path).with_context(|| {
            format!(
                "could not move projectless workspace {} under ~/.waku/projects",
                old_path.display()
            )
        })?;
        task_state.projects[index].name = crate::model::Project::PROJECTLESS_NAME.to_owned();
        task_state.projects[index].path = workspace.cwd;
        task_store
            .save(task_state)
            .context("could not persist migrated projectless workspace")?;
    }
    Ok(())
}

impl Backend for WakuBackend {
    fn start(&self, publisher: crate::RuntimePublisher) -> anyhow::Result<()> {
        self.team_runtime.start(publisher)?;
        if let Some(owner) = &self.gateway_owner
            && let Err(error) = owner.start()
        {
            self.team_runtime.shutdown();
            return Err(error);
        }
        Ok(())
    }
    fn handle(&self, request: Request, events: EventSink) -> anyhow::Result<ResponsePayload> {
        let session_id = request.session_id;
        let runtime_id = request.runtime_id;
        match request.command {
            Command::ListConnectedMobileDevices => {
                anyhow::bail!("connection presence is served by the transport")
            }
            Command::QueueTeamTask {
                run_id,
                project_id,
                expected_definition_revision,
                team_id,
                source_prompt,
                attachments,
            } => {
                let _cleanup = self.artifact_cleanup_gate.lock();
                let gate = self.task_start_gate(session_id);
                let _guard = gate.lock();
                anyhow::ensure!(
                    !self.sessions.lock().contains_key(&session_id),
                    "Use New task to invoke a team"
                );
                anyhow::ensure!(
                    !self.removed_session_ids.lock().contains(&session_id),
                    "This task was removed"
                );
                let mut state = self.task_state.lock();
                anyhow::ensure!(
                    state.projects.iter().any(|p| p.id == project_id),
                    "Choose an existing project"
                );
                let binding = self.teams.binding_for_task(session_id)?;
                if binding.is_none() {
                    if let Some(existing) = state.sessions.iter_mut().find(|s| s.id == session_id) {
                        self.task_store.hydrate(existing)?;
                        anyhow::ensure!(
                            existing.project_id == project_id
                                && !existing.has_started()
                                && existing.turns.is_empty()
                                && existing.queued_messages.is_empty(),
                            "Use New task to invoke a team"
                        );
                    }
                }
                let definitions = self.control.load()?;
                let teams: Vec<_> = definitions
                    .records
                    .iter()
                    .filter_map(|r| {
                        if let waku_protocol::control::ControlRecord::Team(t) = r {
                            Some(t.clone())
                        } else {
                            None
                        }
                    })
                    .collect();
                // For exact retries, use the pinned team rather than a renamed/deleted current definition.
                let address_teams = if let Some(binding) = &binding {
                    vec![self.teams.snapshot(binding.run_id)?.team]
                } else {
                    teams
                };
                let invocation =
                    waku_protocol::teams::mentions::resolve(&source_prompt, &address_teams)
                        .map_err(anyhow::Error::msg)?
                        .context("Explicit @team invocation required")?;
                anyhow::ensure!(
                    invocation.team_id == team_id,
                    "The team mention changed; choose the team again"
                );
                let access = if let Some(binding) = &binding {
                    self.teams.snapshot(binding.run_id)?.access
                } else {
                    let team = address_teams
                        .iter()
                        .find(|t| t.id == team_id)
                        .context("Team definition missing")?;
                    let lead = team
                        .members
                        .iter()
                        .find(|m| m.parent_id.is_none())
                        .context("Team lead missing")?;
                    definitions
                        .records
                        .iter()
                        .find_map(|r| match r {
                            waku_protocol::control::ControlRecord::Agent(a)
                                if a.id == lead.agent_id =>
                            {
                                Some(a.access.clone())
                            }
                            _ => None,
                        })
                        .context("Team lead profile missing")?
                };
                let input_data = if let Some(binding) = &binding {
                    self.teams.queued_input_data(binding.run_id, &attachments)?
                } else {
                    self.teams
                        .snapshot_inputs(&self.attachments, &attachments)?
                };
                let snapshot = self.teams.queue_default_task(
                    crate::teams::PrepareRun {
                        account_scope: waku_credentials::cloud::status()?.workspace_id,
                        id: run_id,
                        root_task_id: session_id,
                        project_id,
                        team_id,
                        expected_definition_revision,
                        objective: invocation.objective,
                        limits: Default::default(),
                        access,
                        input_data,
                        source_attachments: attachments,
                        source_prompt: Some(source_prompt),
                        origin: None,
                    },
                    crate::model::unix_time(),
                )?;
                self.teams.materialize_run(
                    snapshot.id,
                    &self.task_store,
                    &mut state,
                    crate::model::unix_time(),
                )?;
                let session = state
                    .sessions
                    .iter_mut()
                    .find(|s| s.id == session_id)
                    .context("Team root remains pending; retry the same invocation")?;
                self.task_store.hydrate(session)?;
                let session = session.clone();
                self.team_runtime.wake();
                Ok(ResponsePayload::TeamTaskQueued { snapshot, session })
            }
            Command::QueueTeamFollowUp { run_id, message } => {
                let gate = self.task_start_gate(session_id);
                let _guard = gate.lock();
                anyhow::ensure!(
                    !self.removed_session_ids.lock().contains(&session_id),
                    "This task was removed"
                );
                let message_id = message.id;
                let snapshot = self.teams.queue_followup(
                    run_id,
                    session_id,
                    message,
                    crate::model::unix_time(),
                )?;
                self.teams.materialize_followups(
                    run_id,
                    &self.task_store,
                    &mut self.task_state.lock(),
                )?;
                if let Some(followup) = snapshot
                    .follow_ups
                    .iter()
                    .find(|f| f.message.id == message_id)
                {
                    self.team_runtime
                        .publish_followup(session_id, followup.message.clone())?;
                }
                self.team_runtime.wake();
                Ok(ResponsePayload::TeamFollowUpQueued { snapshot })
            }
            Command::PrepareTeamRun {
                run_id,
                expected_definition_revision,
                team_id,
                objective,
                limits,
                access,
            } => {
                let _cleanup = self.artifact_cleanup_gate.lock();
                let gate = self.task_start_gate(session_id);
                let _guard = gate.lock();
                anyhow::ensure!(
                    !self.sessions.lock().contains_key(&session_id),
                    "Use a new idle task for team preparation"
                );
                let root = {
                    let mut state = self.task_state.lock();
                    let root = state
                        .sessions
                        .iter_mut()
                        .find(|s| s.id == session_id)
                        .context("Persist the root task before preparing a team run")?;
                    self.task_store.hydrate(root)?;
                    anyhow::ensure!(
                        self.task_store.contains_session(root.id)?,
                        "Persist the root task before preparing a team run"
                    );
                    anyhow::ensure!(
                        root.turns.is_empty() && root.status == SessionStatus::Idle,
                        "Prepare a new idle task for a team run"
                    );
                    root.clone()
                };
                self.check_ready(root.project_id, team_id)?;
                let snapshot = self.teams.prepare(
                    crate::teams::PrepareRun {
                        account_scope: waku_credentials::cloud::status()?.workspace_id,
                        id: run_id,
                        root_task_id: root.id,
                        project_id: root.project_id,
                        team_id,
                        expected_definition_revision,
                        objective,
                        input_data: vec![],
                        source_attachments: vec![],
                        source_prompt: None,
                        origin: None,
                        limits,
                        access,
                    },
                    crate::model::unix_time(),
                )?;
                self.team_runtime.wake();
                Ok(ResponsePayload::TeamRun { snapshot })
            }
            Command::LoadCommandResourceUsage { project_id } => {
                Ok(ResponsePayload::CommandResourceUsage {
                    usage: self.teams.command_resource_usage(project_id)?,
                })
            }
            Command::ListRemoteExecutions { query } => Ok(ResponsePayload::RemoteExecutions {
                page: self.teams.list_remote_executions(query)?,
            }),
            Command::ListTeamRuns {
                project_id,
                team_id,
                after,
                limit,
            } => Ok(ResponsePayload::TeamRuns {
                page: self.teams.list_runs(project_id, team_id, after, limit)?,
            }),
            Command::ListTeamDecisions {
                project_id,
                pending_only,
                after,
                limit,
            } => Ok(ResponsePayload::TeamDecisions {
                page: self
                    .teams
                    .list_decisions(project_id, pending_only, after, limit)?,
            }),
            Command::ResolveTeamDecision {
                decision_id,
                expected_revision,
                approve,
            } => {
                let decision = self.teams.resolve_decision(
                    decision_id,
                    expected_revision,
                    approve,
                    crate::model::unix_time(),
                )?;
                self.team_runtime.wake();
                Ok(ResponsePayload::TeamDecision { decision })
            }
            Command::PrepareTeamIntegration {
                run_id,
                expected_revision,
            } => {
                let source = self.team_integration_source(run_id)?;
                Ok(ResponsePayload::TeamIntegration {
                    review: self.teams.prepare_source_integration(
                        run_id,
                        expected_revision,
                        &source,
                        crate::model::unix_time(),
                    )?,
                })
            }
            Command::ApplyTeamIntegration {
                id,
                expected_revision,
            } => {
                let source =
                    self.team_integration_source(self.teams.source_integration_run(id)?)?;
                Ok(ResponsePayload::TeamIntegration {
                    review: self.teams.apply_source_integration(
                        id,
                        expected_revision,
                        &source,
                        crate::model::unix_time(),
                    )?,
                })
            }
            Command::ReconcileTeamIntegration {
                id,
                expected_revision,
                keep_changes,
            } => {
                let source =
                    self.team_integration_source(self.teams.source_integration_run(id)?)?;
                Ok(ResponsePayload::TeamIntegration {
                    review: self.teams.reconcile_source_integration(
                        id,
                        expected_revision,
                        keep_changes,
                        &source,
                        crate::model::unix_time(),
                    )?,
                })
            }
            Command::GetTeamRecovery {
                run_id,
                assignment_id,
            } => {
                let (review, snapshot) = self.teams.recovery_review(run_id, assignment_id)?;
                Ok(ResponsePayload::TeamRecovery { review, snapshot })
            }
            Command::ConfirmTeamRecovery {
                run_id,
                assignment_id,
                attempt_id,
                expected_revision,
                confirmation,
            } => {
                let (review, snapshot) = self.team_runtime.confirm_recovery(
                    run_id,
                    assignment_id,
                    attempt_id,
                    expected_revision,
                    confirmation,
                )?;
                Ok(ResponsePayload::TeamRecovery { review, snapshot })
            }
            Command::ResumeTeamAssignment {
                run_id,
                assignment_id,
                expected_revision,
            } => Ok(ResponsePayload::TeamRun {
                snapshot: self.team_runtime.resume_checkpoint(
                    run_id,
                    assignment_id,
                    expected_revision,
                )?,
            }),
            Command::GetTeamRun { run_id } => Ok(ResponsePayload::TeamRun {
                snapshot: self
                    .teams
                    .reconcile_expired(run_id, crate::model::unix_time())?,
            }),
            Command::GetTeamAudit {
                run_id,
                after,
                limit,
            } => Ok(ResponsePayload::TeamAudit {
                events: self.teams.audit_events(run_id, after, limit)?,
            }),
            Command::StopTeamRun {
                run_id,
                expected_revision,
            } => {
                let snapshot =
                    self.teams
                        .stop(run_id, expected_revision, crate::model::unix_time())?;
                self.team_runtime.cancel_run(run_id);
                Ok(ResponsePayload::TeamRun { snapshot })
            }
            Command::LoadUsageLedger { query } => Ok(ResponsePayload::UsageLedger {
                page: self.control.usage_ledger(query)?,
            }),
            Command::ListInboxHistory { query } => {
                let syncing = self.control.sync_task_inbox(&self.task_store)?;
                let mut page = self.control.inbox_history(query)?;
                page.task_history_syncing = syncing;
                Ok(ResponsePayload::InboxHistory { page })
            }
            Command::LoadInboxNotifications { after } => {
                let syncing = self.control.sync_task_inbox(&self.task_store)?;
                Ok(ResponsePayload::InboxNotifications {
                    batch: if syncing {
                        None
                    } else {
                        Some(
                            self.control
                                .inbox_notification_batch(after, crate::model::unix_time())?,
                        )
                    },
                })
            }
            Command::LoadInbox => Ok(ResponsePayload::Inbox {
                snapshot: self.control.load_inbox()?,
            }),
            Command::ApplyGatewayInbox { request } => Ok(ResponsePayload::InboxWrite {
                receipt: self.control.apply_gateway_inbox(
                    request,
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_millis()
                        .try_into()?,
                )?,
            }),
            Command::UpdateInboxItem {
                expected_revision,
                key,
                action,
            } => Ok(ResponsePayload::Inbox {
                snapshot: self
                    .control
                    .update_inbox_item(expected_revision, key, action)?,
            }),
            Command::SetNotificationPolicy {
                expected_revision,
                policy,
            } => Ok(ResponsePayload::Inbox {
                snapshot: self
                    .control
                    .set_notification_policy(expected_revision, policy)?,
            }),
            Command::LoadWorkspaceControl => Ok(ResponsePayload::WorkspaceControl {
                snapshot: self.control.load()?,
            }),
            Command::SaveWorkspaceRecord {
                expected_revision,
                record,
            } => Ok(ResponsePayload::WorkspaceControl {
                snapshot: self
                    .control
                    .save_client_record(expected_revision, pin_agent_model(record))?,
            }),
            Command::RemoveWorkspaceRecord {
                expected_revision,
                id,
            } => Ok(ResponsePayload::WorkspaceControl {
                snapshot: self.control.remove(expected_revision, id)?,
            }),
            Command::StartAutomation {
                id,
                definition_id,
                expected_definition_revision,
            } => {
                let project = self.control.load()?.records.iter().find_map(|r| match r {
                    waku_protocol::control::ControlRecord::Workflow(w) if w.id == definition_id => {
                        Some(w.project_id)
                    }
                    waku_protocol::control::ControlRecord::Routine(r) if r.id == definition_id => {
                        Some(r.project_id)
                    }
                    _ => None,
                });
                if let Some(project) = project {
                    self.check_ready(project, definition_id)?;
                }
                let projects = self
                    .task_state
                    .lock()
                    .projects
                    .iter()
                    .map(|p| p.id)
                    .collect();
                let run = self.teams.start_project_automation(
                    &projects,
                    id,
                    definition_id,
                    expected_definition_revision,
                    crate::model::unix_time(),
                )?;
                self.team_runtime.wake();
                Ok(ResponsePayload::AutomationRun { run })
            }
            Command::GetAutomationRun { id } => match self.teams.automation_run(id) {
                Ok(run) => Ok(ResponsePayload::AutomationRun { run }),
                Err(error)
                    if matches!(
                        error.downcast_ref::<rusqlite::Error>(),
                        Some(rusqlite::Error::QueryReturnedNoRows)
                    ) =>
                {
                    Ok(ResponsePayload::AutomationMissing { id })
                }
                Err(error) => Err(error),
            },
            Command::ListAutomationRuns {
                pending_only,
                project_id,
                definition_id,
                after,
                limit,
            } => Ok(ResponsePayload::AutomationRuns {
                page: self.teams.automation_runs(
                    pending_only,
                    project_id,
                    definition_id,
                    after,
                    limit,
                )?,
            }),
            Command::GetWorkflowInsights { id } => Ok(ResponsePayload::WorkflowInsights {
                insights: self.teams.workflow_insights(id)?,
            }),
            Command::ResolveAutomationGate {
                id,
                expected_revision,
                stage,
                approved,
            } => {
                let run = self.teams.resolve_automation_gate(
                    id,
                    expected_revision,
                    stage,
                    approved,
                    crate::model::unix_time(),
                )?;
                self.team_runtime.wake();
                Ok(ResponsePayload::AutomationRun { run })
            }
            Command::StopAutomation {
                id,
                expected_revision,
            } => {
                let run =
                    self.teams
                        .stop_automation(id, expected_revision, crate::model::unix_time())?;
                self.team_runtime.wake();
                Ok(ResponsePayload::AutomationRun { run })
            }
            Command::SetRoutinePaused {
                id,
                expected_revision,
                paused,
            } => {
                let snapshot = self.teams.set_routine_paused(
                    id,
                    expected_revision,
                    paused,
                    crate::model::unix_time(),
                )?;
                self.team_runtime.wake();
                Ok(ResponsePayload::WorkspaceControl { snapshot })
            }
            Command::PreviewRoutineSchedule { request } => {
                Ok(ResponsePayload::RoutineSchedulePreview {
                    preview: crate::routine_schedule::preview(&request, crate::model::unix_time())?,
                })
            }
            Command::GenerateWorkflow {
                project_id,
                prompt,
                provider,
                account_id,
                model,
            } => {
                let project = self.project_path(project_id)?;
                let options = self.text_options(provider, account_id, model)?;
                let workflow = crate::workflow_library::draft(
                    &self.control.load()?,
                    project_id,
                    &project,
                    prompt,
                    |question| crate::workflow_library::ask(provider, options, question),
                )?;
                Ok(ResponsePayload::WorkflowDraft { workflow })
            }
            Command::PrepareProject { source } => Ok(ResponsePayload::ProjectFolder {
                path: crate::project_folder::prepare(&source)?,
            }),
            Command::CreateProject { name } => Ok(ResponsePayload::ProjectFolder {
                path: crate::project_folder::create(&name)?,
            }),
            Command::StartAgency { start } => {
                let project = self.project_path(start.project_id)?;
                let plan = crate::project_folder::agency_plan(&project)?;
                crate::delivery::ensure_history(&project)?;
                self.control
                    .start_agency(&start, &plan, crate::model::unix_time())?;
                self.board_changed()
            }
            Command::OpenNextStage { project_id } => {
                self.control.open_next_stage(project_id)?;
                self.board_changed()
            }
            Command::PauseAgency { project_id, paused } => {
                self.control.pause_agency(project_id, paused)?;
                self.board_changed()
            }
            Command::SetAgencyAutonomy {
                project_id,
                autonomy,
            } => {
                self.control.set_agency_autonomy(project_id, autonomy)?;
                self.board_changed()
            }
            Command::EndAgency { project_id } => {
                self.control.end_agency(project_id)?;
                self.board_changed()
            }
            Command::ReadProjectOrigin { project_id } => Ok(ResponsePayload::ProjectOrigin {
                origin: crate::project_folder::origin(&self.project_path(project_id)?),
            }),
            Command::ListProjectAssets { project_id } => {
                let (assets, more) = crate::assets::list(&self.project_path(project_id)?);
                Ok(ResponsePayload::ProjectAssets { assets, more })
            }
            Command::ReadProjectAsset { project_id, path } => Ok(ResponsePayload::BlobData {
                bytes: crate::assets::read(&self.project_path(project_id)?, &path)?,
            }),
            Command::ListKits { project_id } => {
                ensure_shell_environment();
                let project = project_id.map(|id| self.project_path(id)).transpose()?;
                Ok(ResponsePayload::Kits {
                    kits: crate::kits::kits(project.as_deref(), |command| {
                        crate::command_env::find_executable(command).is_some()
                    }),
                })
            }
            Command::ListWorkflowFiles { project_id } => Ok(ResponsePayload::WorkflowFiles {
                files: crate::workflow_library::files(&self.project_path(project_id)?)?,
            }),
            Command::OpenWorkflow {
                project_id,
                origin,
                provider,
                account_id,
                model,
            } => {
                let workflow = crate::workflow_library::open(
                    &self.control,
                    project_id,
                    &self.project_path(project_id)?,
                    &origin,
                    &crate::workflow_library::AgentDefaults {
                        provider,
                        account_id,
                        model,
                    },
                    pin_agent_model,
                )?;
                Ok(ResponsePayload::WorkflowOpened {
                    workflow,
                    snapshot: self.control.load()?,
                })
            }
            Command::ExportWorkflow { id } => {
                let snapshot = self.control.load()?;
                let project = snapshot
                    .records
                    .iter()
                    .find_map(|record| match record {
                        waku_protocol::control::ControlRecord::Workflow(workflow)
                            if workflow.id == id =>
                        {
                            Some(workflow.project_id)
                        }
                        _ => None,
                    })
                    .context("Save this workflow before exporting it")?;
                Ok(ResponsePayload::WorkflowExported {
                    path: crate::workflow_library::export(
                        &self.project_path(project)?,
                        &snapshot,
                        id,
                    )?,
                })
            }
            Command::ImportWorkspaceArtifact { .. } => bail!(
                "Artifacts are published by agents. Ask a task or team to create the document."
            ),
            Command::ListArtifactRetention { query } => {
                let state = self.task_state.lock();
                let sessions = self.sessions.lock();
                let (tasks, projects) = artifact_protection(&state, &sessions);
                Ok(ResponsePayload::ArtifactRetention {
                    page: self
                        .control
                        .list_artifact_retention(&query, &tasks, &projects)?,
                })
            }
            Command::CleanupArtifact { request } => {
                // Exclude provider startup until the durable cleanup claim lands.
                let _cleanup = self.artifact_cleanup_gate.lock();
                let gate = self.task_start_gate(request.expected.task_id.unwrap_or(Uuid::nil()));
                let _task = gate.lock();
                let state = self.task_state.lock();
                let sessions = self.sessions.lock();
                let (tasks, projects) = artifact_protection(&state, &sessions);
                Ok(ResponsePayload::ArtifactCleaned {
                    receipt: self.control.cleanup_artifact(
                        &request,
                        &tasks,
                        &projects,
                        crate::model::unix_time(),
                    )?,
                })
            }
            Command::ListArtifactLibrary { query } => Ok(ResponsePayload::ArtifactLibrary {
                page: self.control.list_artifacts(&query)?,
            }),
            Command::ReadArtifactHtmlManifest { query } => {
                Ok(ResponsePayload::ArtifactHtmlManifest {
                    result: self.teams.read_artifact_html_manifest(&query)?,
                })
            }
            Command::ReadArtifactHtmlSource { query } => Ok(ResponsePayload::ArtifactHtmlSource {
                result: self.teams.read_artifact_html_source(&query)?,
            }),
            Command::ReadWorkflowHtml { query } => Ok(ResponsePayload::WorkflowHtml {
                result: self.teams.read_workflow_html(&query)?,
            }),
            Command::ReadArtifactDocument { query } => Ok(ResponsePayload::ArtifactDocument {
                document: self.control.read_artifact_document(&query)?,
            }),
            Command::RenderArtifactPdfPage { query } => Ok(ResponsePayload::ArtifactPdfPage {
                page: self.control.render_artifact_pdf(&query)?,
            }),
            Command::ReadWorkflowPdfPage { query } => Ok(ResponsePayload::WorkflowPdfPage {
                result: self.teams.read_workflow_pdf_page(&query)?,
            }),
            Command::ReadWorkspaceArtifact { id } => Ok(ResponsePayload::BlobData {
                bytes: self.control.read_document(id)?,
            }),
            Command::AttachSession => {
                if let Some(runtime_id) = self.team_runtime.runtime(session_id) {
                    return Ok(ResponsePayload::SessionRuntime {
                        runtime_id: Some(runtime_id),
                        supports_steer: false,
                    });
                }
                let sessions = self.sessions.lock();
                let Some((runtime_id, driver)) = sessions.get(&session_id) else {
                    return Ok(ResponsePayload::SessionRuntime {
                        runtime_id: None,
                        supports_steer: false,
                    });
                };
                Ok(ResponsePayload::SessionRuntime {
                    runtime_id: Some(*runtime_id),
                    supports_steer: driver.supports_steer(),
                })
            }
            Command::GetSettings => Ok(ResponsePayload::Settings {
                settings: self.settings.get(),
            }),
            Command::UpdateSettings { settings } => {
                self.settings.replace(settings)?;
                self.team_runtime.wake();
                Ok(ResponsePayload::Ack)
            }
            Command::LoadBoard { project_id } => Ok(ResponsePayload::Board {
                board: self.control.board(project_id, crate::model::unix_time())?,
            }),
            Command::SaveGoal { goal } => {
                self.control.save_goal(&goal, crate::model::unix_time())?;
                self.board_changed()
            }
            Command::RemoveGoal { id } => {
                self.control.remove_goal(id, crate::model::unix_time())?;
                self.board_changed()
            }
            Command::SaveBoardTask {
                task,
                expected_revision,
                start,
            } => {
                if start {
                    self.check_agent_ready(task.project_id, task.owner)?;
                }
                self.control.save_board_task(
                    &task,
                    expected_revision,
                    start,
                    crate::model::unix_time(),
                )?;
                self.board_changed()
            }
            Command::MoveBoardTask {
                id,
                expected_revision,
                state,
                message,
            } => {
                if state == waku_protocol::board::BoardState::Ready {
                    let task = self.control.board_task(id)?;
                    self.check_agent_ready(task.project_id, task.owner)?;
                }
                // Accepting an agency's work also brings it into the project.
                if state == waku_protocol::board::BoardState::Done
                    && self.control.agency_of_task(id)?.is_some()
                {
                    if let Some(files) = self.team_runtime.accept_agency_task(id)? {
                        anyhow::bail!(
                            "The project changed the same lines in {}. Send the task back and ask its agent to bring both together",
                            files.join(", ")
                        );
                    }
                    return self.board_changed();
                }
                self.control.move_board_task(
                    id,
                    expected_revision,
                    state,
                    message.as_deref(),
                    crate::model::unix_time(),
                )?;
                self.board_changed()
            }
            Command::StopBoardTask { id } => {
                self.team_runtime.stop_board_task(id)?;
                self.board_changed()
            }
            Command::RemoveBoardTask {
                id,
                expected_revision,
            } => {
                self.control
                    .remove_board_task(id, expected_revision, crate::model::unix_time())?;
                self.board_changed()
            }
            Command::PauseAgent { agent_id, paused } => {
                self.control.pause_agent(agent_id, paused)?;
                self.board_changed()
            }
            Command::ReassignAgentTasks { from, to } => {
                self.control
                    .reassign_agent_tasks(from, to, crate::model::unix_time())?;
                self.board_changed()
            }
            Command::SaveWorkBudget { scope, id, budget } => {
                self.control.save_work_budget(scope, id, &budget)?;
                self.board_changed()
            }
            Command::OverrideWorkBudget { scope, id, allow } => {
                self.control
                    .override_work_budget(scope, id, allow, crate::model::unix_time())?;
                self.board_changed()
            }
            Command::ListModelServers => Ok(self.model_servers()),
            Command::SaveModelServer { server, key } => {
                self.settings
                    .update(|settings| crate::model_servers::save(settings, server, key))?;
                self.team_runtime.wake();
                Ok(self.model_servers())
            }
            Command::RemoveModelServer { id } => {
                self.settings
                    .update(|settings| crate::model_servers::remove(settings, id))?;
                Ok(self.model_servers())
            }
            Command::ListHarnessAccounts => Ok(self.harness_accounts()),
            Command::SaveHarnessAccount {
                id,
                provider,
                name,
                directory,
            } => {
                let path = self.settings.path();
                let root = path.parent().context("Settings folder is unavailable")?;
                self.settings.update(|settings| {
                    crate::accounts::save(settings, root, id, provider, &name, directory)
                })?;
                self.team_runtime.wake();
                Ok(self.harness_accounts())
            }
            Command::RemoveHarnessAccount { id } => {
                self.settings
                    .update(|settings| crate::accounts::remove(settings, id))?;
                Ok(self.harness_accounts())
            }
            Command::SignInHarnessAccount {
                provider,
                account_id,
            } => {
                let home = crate::accounts::home(&self.settings.get(), provider, account_id)?;
                self.account_sign_ins.start(
                    self.provider_binary(provider)?,
                    provider,
                    account_id,
                    home,
                )?;
                Ok(self.harness_accounts())
            }
            Command::CancelHarnessSignIn {
                provider,
                account_id,
            } => {
                self.account_sign_ins.cancel(provider, account_id);
                Ok(self.harness_accounts())
            }
            Command::ProbeProvider {
                provider,
                binary_override,
                discover_models,
                probe_version,
            } => {
                ensure_shell_environment();
                let mut probe = match binary_override.as_deref() {
                    override_value if discover_models || probe_version => {
                        crate::model::provider_probe(provider, override_value)
                    }
                    override_value => crate::model::cached_provider_probe(provider, override_value),
                };
                let version = probe_version
                    .then(|| {
                        probe
                            .path
                            .as_deref()
                            .and_then(crate::model::probe_provider_version)
                    })
                    .flatten();
                if discover_models {
                    probe = crate::model::discover_provider_models(probe);
                }
                Ok(ResponsePayload::ProviderProbe { probe, version })
            }
            Command::FetchPlanUsage {
                provider,
                binary_override,
                cli_version,
                account_id,
            } => {
                let home = crate::accounts::home(&self.settings.get(), provider, account_id)?;
                let usage = match provider {
                    crate::model::ProviderKind::Claude => {
                        Some(crate::usage::fetch_claude_plan_usage(
                            home.as_deref(),
                            cli_version.as_deref(),
                        )?)
                    }
                    crate::model::ProviderKind::Codex => {
                        Some(crate::usage::fetch_codex_plan_usage(home.as_deref())?)
                    }
                    crate::model::ProviderKind::OpenCode => {
                        crate::usage::fetch_opencode_go_plan_usage()?
                    }
                    crate::model::ProviderKind::Grok => {
                        ensure_shell_environment();
                        let probe = match binary_override.as_deref() {
                            override_value => {
                                crate::model::provider_probe(provider, override_value)
                            }
                        };
                        let binary = probe.path.ok_or_else(|| anyhow!("grok is not installed"))?;
                        Some(crate::usage::fetch_grok_plan_usage(&binary)?)
                    }
                    _ => bail!("provider has no plan usage fetcher"),
                };
                Ok(ResponsePayload::PlanUsage { usage })
            }
            Command::ProbeComputerPermissions { prompt } => {
                Ok(ResponsePayload::ComputerPermissions {
                    permissions: crate::computer_use::probe_permissions(prompt)?,
                })
            }
            Command::TranscribeWav { language, bytes } => Ok(ResponsePayload::Transcript {
                text: crate::speech::transcribe_wav(&bytes, &language)?,
            }),
            Command::LoadUsageHistory {
                window,
                project_roots,
            } => {
                let rates = crate::usage_history::load_rate_table(&self.usage_rates_dir);
                let history = crate::usage_history::scan(
                    &mut self.usage_scan_cache.lock(),
                    &rates,
                    window,
                    &project_roots,
                    &crate::usage_history::provider_roots(&self.settings.get()),
                );
                Ok(ResponsePayload::UsageHistory { history })
            }
            Command::LoadSkills { projects } => {
                let locations = crate::skills::skill_locations(&projects);
                Ok(ResponsePayload::SkillsCatalog {
                    catalog: crate::skills::scan_skills(&locations),
                })
            }
            Command::SetSkillsEnabled { dirs, enabled } => {
                for dir in dirs {
                    crate::skills::set_skill_enabled(&dir, enabled)
                        .map_err(|error| anyhow!(error))?;
                }
                Ok(ResponsePayload::Ack)
            }
            Command::TrashSkills { dirs } => {
                crate::skills::trash_skills(&dirs).map_err(|error| anyhow!(error))?;
                Ok(ResponsePayload::Ack)
            }
            Command::LoadTaskState => {
                let mut state = self.task_state.lock();
                if let Err(error) = self.teams.materialize_pending(
                    &self.task_store,
                    &mut state,
                    crate::model::unix_time(),
                ) {
                    eprintln!("Could not materialize queued team tasks: {error}");
                }
                let team_projections = self
                    .teams
                    .task_projections(state.sessions.iter().map(|s| s.id))?;
                for session in &mut state.sessions {
                    if let Some((binding, status)) = team_projections.get(&session.id) {
                        session.team_assignment = Some(binding.clone());
                        session.team_assignment_status = Some(*status);
                    }
                }
                Ok(ResponsePayload::TaskState {
                    projects: state.projects.clone(),
                    sessions: state
                        .sessions
                        .iter()
                        .map(AgentSession::list_projection)
                        .collect(),
                    default_cwd: self.default_cwd.clone(),
                    projectless_root: crate::projectless::workspace_root(),
                })
            }
            Command::SaveTaskState {
                projects,
                live_session_ids: _,
                sessions,
            } => {
                let active_runtimes = self
                    .sessions
                    .lock()
                    .iter()
                    .map(|(session_id, (runtime_id, _))| (*session_id, *runtime_id))
                    .collect::<HashMap<_, _>>();
                let mut state = self.task_state.lock();
                let removed_session_ids = self.removed_session_ids.lock();
                let removed_project_ids = self.removed_project_ids.lock();
                for project in projects
                    .into_iter()
                    .filter(|p| !removed_project_ids.contains(&p.id))
                {
                    if let Some(existing) = state
                        .projects
                        .iter_mut()
                        .find(|existing| existing.id == project.id)
                    {
                        *existing = project;
                    } else {
                        state.projects.push(project);
                    }
                }
                let sessions = sessions
                    .into_iter()
                    .filter(|session| {
                        !removed_session_ids.contains(&session.id)
                            && !removed_project_ids.contains(&session.project_id)
                    })
                    .collect::<Vec<_>>();
                drop(removed_session_ids);
                drop(removed_project_ids);
                let saved_ids = sessions
                    .iter()
                    .map(|session| session.id)
                    .collect::<Vec<_>>();
                let team_task_ids = self.teams.team_task_ids(sessions.iter().map(|s| s.id))?;
                for mut session in sessions {
                    if team_task_ids.contains(&session.id) {
                        continue;
                    }
                    if let Some(existing) = state
                        .sessions
                        .iter_mut()
                        .find(|existing| existing.id == session.id)
                    {
                        if session_projection_precedes(
                            existing,
                            &session,
                            active_runtimes.get(&session.id).copied(),
                        ) {
                            merge_stale_session_metadata(existing, session);
                        } else {
                            preserve_daemon_checkpoints(existing, &mut session);
                            *existing = session;
                        }
                    } else {
                        state.sessions.push(session);
                    }
                }
                let used_project_ids = state
                    .sessions
                    .iter()
                    .map(|session| session.project_id)
                    .collect::<std::collections::HashSet<_>>();
                state.projects.retain(|project| {
                    !project.is_projectless() || used_project_ids.contains(&project.id)
                });
                for session_id in &saved_ids {
                    state.mark_session_dirty(*session_id);
                }
                self.task_store.save(&mut state)?;
                let sessions: Vec<_> = saved_ids
                    .into_iter()
                    .filter_map(|session_id| {
                        state
                            .sessions
                            .iter()
                            .find(|session| session.id == session_id)
                            .cloned()
                    })
                    .collect();
                // The save above can adopt full transcripts for every session
                // the client touched. Keep only the recent window resident;
                // the echoed clones above still carry the saved detail.
                trim_resident_transcripts(&mut state, &active_runtimes.keys().copied().collect());
                let projects = state.projects.clone();
                drop(state);
                for session in &sessions {
                    if let Err(error) = self.control.capture_agent_documents(session, &projects) {
                        eprintln!("Could not collect agent documents: {error}");
                    }
                }
                Ok(ResponsePayload::TaskStateSaved { sessions })
            }
            Command::RemoveProject { project_id } => {
                // Serialize with provider/team startup before inspecting status.
                let _cleanup = self.artifact_cleanup_gate.lock();
                let mut state = self.task_state.lock();
                anyhow::ensure!(
                    !state
                        .sessions
                        .iter()
                        .any(|s| s.project_id == project_id && s.is_busy()),
                    "Stop the project's running tasks before removing it."
                );
                let mut after = None;
                loop {
                    let page = self.teams.list_runs(Some(project_id), None, after, 64)?;
                    anyhow::ensure!(
                        !page
                            .runs
                            .iter()
                            .any(|r| r.status == waku_protocol::teams::TeamRunStatus::Active),
                        "Stop the project's running teams before removing it."
                    );
                    after = page.next_cursor;
                    if after.is_none() {
                        break;
                    }
                }
                let removed: HashSet<_> = state
                    .sessions
                    .iter()
                    .filter(|s| s.project_id == project_id)
                    .map(|s| s.id)
                    .collect();
                self.removed_session_ids
                    .lock()
                    .extend(removed.iter().copied());
                self.removed_project_ids.lock().insert(project_id);
                state.sessions.retain(|s| s.project_id != project_id);
                state.projects.retain(|p| p.id != project_id);
                self.task_store.save(&mut state)?;
                drop(state);
                self.sessions.lock().retain(|id, _| !removed.contains(id));
                self.terminals.lock().retain(|id, _| !removed.contains(id));
                Ok(ResponsePayload::Ack)
            }
            Command::RemoveSession => {
                let gate = self.task_start_gate(session_id);
                let _guard = gate.lock();
                if let Some(binding) = self.teams.binding_for_task(session_id)? {
                    // Removing one assignment stops its owning run before any
                    // task row can disappear. The dispatcher never recreates it.
                    for attempt in 0..4 {
                        let run = self.teams.snapshot(binding.run_id)?;
                        if run.status != waku_protocol::teams::TeamRunStatus::Active {
                            break;
                        }
                        match self
                            .teams
                            .stop(run.id, run.revision, crate::model::unix_time())
                        {
                            Ok(_) => break,
                            Err(error) if attempt == 3 => {
                                return Err(error)
                                    .context("Could not stop team before removing task");
                            }
                            Err(_) => {}
                        }
                    }
                    self.team_runtime.cancel_run(binding.run_id);
                }
                {
                    let mut state = self.task_state.lock();
                    self.removed_session_ids.lock().insert(session_id);
                    let project_id = state
                        .sessions
                        .iter()
                        .find(|session| session.id == session_id)
                        .map(|session| session.project_id);
                    state.sessions.retain(|session| session.id != session_id);
                    if let Some(project_id) = project_id {
                        let remove_project = state
                            .projects
                            .iter()
                            .find(|project| project.id == project_id)
                            .is_some_and(Project::is_projectless)
                            && !state
                                .sessions
                                .iter()
                                .any(|session| session.project_id == project_id);
                        if remove_project {
                            state.projects.retain(|project| project.id != project_id);
                        }
                    }
                    self.task_store.save(&mut state)?;
                }
                let removed = self.sessions.lock().remove(&session_id);
                drop(removed);
                Ok(ResponsePayload::Ack)
            }
            Command::HydrateSession { session_id } => {
                // Live runtimes stay resident; everything else is trimmed to
                // the recency window once the response is built.
                let mut pinned: HashSet<Uuid> = self.sessions.lock().keys().copied().collect();
                let mut state = self.task_state.lock();
                let session = if let Some(session) = state
                    .sessions
                    .iter_mut()
                    .find(|session| session.id == session_id)
                {
                    self.task_store.hydrate(session)?;
                    Some(session.clone())
                } else {
                    None
                };
                pinned.extend(self.team_runtime.pinned());
                trim_resident_transcripts(&mut state, &pinned);
                Ok(ResponsePayload::Session { session })
            }
            Command::SearchSessionMessages { query, limit } => {
                let matches = self.task_store.session_message_search(query, limit)()?;
                Ok(ResponsePayload::SessionMessageMatches { matches })
            }
            Command::LoadTaskSummaries { ids } => Ok(ResponsePayload::TaskSummaries {
                summaries: self.task_store.task_summaries(ids)()?,
            }),
            Command::ListProviderSessions { provider, limit } => {
                const MAX_PROVIDER_SESSIONS: usize = 500;
                let limit = limit.min(MAX_PROVIDER_SESSIONS);
                if limit == 0 {
                    return Ok(ResponsePayload::ProviderSessions {
                        sessions: Vec::new(),
                    });
                }
                ensure_shell_environment();
                let settings = self.settings.get();
                if settings.disabled_providers.contains(&provider) {
                    return Ok(ResponsePayload::ProviderSessions {
                        sessions: Vec::new(),
                    });
                }
                let binary_override = settings
                    .provider_binary_overrides
                    .get(&provider)
                    .map(String::as_str);
                let Some(binary) = crate::model::provider_probe(provider, binary_override).path
                else {
                    return Ok(ResponsePayload::ProviderSessions {
                        sessions: Vec::new(),
                    });
                };
                // Discovery is deliberately provider-scoped. Opening Resume
                // must not start every installed agent CLI, and another
                // provider is queried only after the user explicitly picks it.
                let mut sessions = match provider {
                    ProviderKind::Amp => {
                        crate::amp_session::list_provider_sessions(&binary, limit)?
                    }
                    // Each account keeps its own conversations, and a task
                    // resumed from one has to run as that account.
                    ProviderKind::Claude | ProviderKind::Codex => {
                        let mut found = Vec::new();
                        let own = std::iter::once((None, None));
                        let saved = settings
                            .harness_accounts
                            .iter()
                            .filter(|account| account.provider == provider)
                            .map(|account| (Some(account.id), Some(account.directory.as_path())));
                        for (id, home) in own.chain(saved) {
                            let listed = if provider == ProviderKind::Claude {
                                crate::claude_session::list_provider_sessions(home, limit)
                            } else {
                                crate::codex_session::list_provider_sessions(&binary, home, limit)
                            };
                            let listed = match listed {
                                Ok(listed) => listed,
                                // A new account has no history yet.
                                Err(_) if id.is_some() => continue,
                                Err(error) => return Err(error),
                            };
                            found.extend(listed.into_iter().map(|mut session| {
                                session.account_id = id;
                                session
                            }));
                        }
                        found
                    }
                    ProviderKind::Cursor | ProviderKind::Fx => {
                        crate::acp_session::list_provider_sessions(provider, &binary, &[], limit)?
                    }
                    ProviderKind::OpenCode => {
                        crate::opencode_session::list_provider_sessions(&binary, limit)?
                    }
                    ProviderKind::OpenCode2 => {
                        crate::opencode2_session::list_provider_sessions(&binary, limit)?
                    }
                    ProviderKind::DeepSeek => {
                        crate::deepseek_session::list_provider_sessions(&binary, limit)?
                    }
                    ProviderKind::Grok => crate::grok_session::list_provider_sessions(limit)?,
                    ProviderKind::Kimi => crate::kimi_session::list_provider_sessions(limit)?,
                    ProviderKind::Antigravity | ProviderKind::Nebius => Vec::new(),
                    ProviderKind::OhMyPi | ProviderKind::Pi => {
                        crate::pi_session::list_provider_sessions(provider, limit)?
                    }
                };
                sessions.sort_by(|a, b| {
                    b.updated_at
                        .cmp(&a.updated_at)
                        .then_with(|| a.title.cmp(&b.title))
                });
                let imported = {
                    let state = self.task_state.lock();
                    state
                        .sessions
                        .iter()
                        .filter_map(|session| session.provider_cursor.as_ref())
                        .map(|cursor| (cursor.provider(), cursor.native_id().to_owned()))
                        .collect::<HashSet<_>>()
                };
                sessions.retain(|session| {
                    !imported.contains(&(session.provider(), session.cursor.native_id().to_owned()))
                });
                sessions.truncate(limit);
                Ok(ResponsePayload::ProviderSessions { sessions })
            }
            Command::LoadProviderSession {
                cursor,
                cwd,
                account_id,
            } => {
                // Preserve every native turn shell for exact provider turn
                // numbering, but bound imported display text to recent turns.
                const VISIBLE_TURN_LIMIT: usize = 100;
                let history = match &cursor {
                    ProviderResumeCursor::Antigravity { .. }
                    | ProviderResumeCursor::Nebius { .. } => {
                        bail!("Nebius native session import is not available yet")
                    }
                    ProviderResumeCursor::Amp { thread_id, .. } => {
                        let binary = self.provider_binary(ProviderKind::Amp)?;
                        crate::amp_session::provider_session_history(
                            &binary,
                            &cwd,
                            thread_id,
                            VISIBLE_TURN_LIMIT,
                        )?
                    }
                    ProviderResumeCursor::Claude { session_id, .. } => {
                        self.provider_binary(ProviderKind::Claude)?;
                        crate::claude_session::provider_session_history(
                            session_id,
                            VISIBLE_TURN_LIMIT,
                        )?
                    }
                    ProviderResumeCursor::Codex { thread_id } => {
                        let binary = self.provider_binary(ProviderKind::Codex)?;
                        let home = crate::accounts::home(
                            &self.settings.get(),
                            ProviderKind::Codex,
                            account_id,
                        )?;
                        crate::codex_session::provider_session_history(
                            &binary,
                            home.as_deref(),
                            thread_id,
                            VISIBLE_TURN_LIMIT,
                        )?
                    }
                    // OpenCode 2 is not an ACP provider: its history comes
                    // from the adopted v2 service's own export route.
                    ProviderResumeCursor::OpenCode2 { session_id, .. } => {
                        let binary = self.provider_binary(ProviderKind::OpenCode2)?;
                        crate::opencode2_session::provider_session_history(
                            &binary,
                            session_id,
                            VISIBLE_TURN_LIMIT,
                        )?
                    }
                    ProviderResumeCursor::Cursor { session_id, .. }
                    | ProviderResumeCursor::Fx { session_id }
                    | ProviderResumeCursor::OpenCode { session_id }
                    | ProviderResumeCursor::Grok { session_id }
                    | ProviderResumeCursor::Kimi { session_id } => {
                        let provider = cursor.provider();
                        let binary = self.provider_binary(provider)?;
                        crate::acp_session::provider_session_history(
                            provider,
                            &binary,
                            &cwd,
                            session_id,
                            VISIBLE_TURN_LIMIT,
                        )?
                    }
                    ProviderResumeCursor::DeepSeek { session_id } => {
                        let binary = self.provider_binary(ProviderKind::DeepSeek)?;
                        crate::deepseek_session::provider_session_history(
                            &binary,
                            session_id,
                            VISIBLE_TURN_LIMIT,
                        )?
                    }
                    ProviderResumeCursor::OhMyPi {
                        session_id,
                        session_file,
                    }
                    | ProviderResumeCursor::Pi {
                        session_id,
                        session_file,
                    } => {
                        self.provider_binary(cursor.provider())?;
                        let session_file = session_file.as_deref().ok_or_else(|| {
                            anyhow!(
                                "{} did not report its native session file",
                                cursor.provider().display_name()
                            )
                        })?;
                        crate::pi_session::provider_session_history(
                            cursor.provider(),
                            session_id,
                            session_file,
                            VISIBLE_TURN_LIMIT,
                        )?
                    }
                };
                Ok(ResponsePayload::ProviderSessionHistory { history })
            }
            Command::LoadComposerDrafts => Ok(ResponsePayload::ComposerDrafts {
                drafts: self.composer_drafts.load()?,
            }),
            Command::SaveComposerDrafts { drafts, generation } => {
                self.composer_drafts.save(drafts, generation)?;
                Ok(ResponsePayload::Ack)
            }
            Command::ApplyComposerDraftChanges { changes } => {
                self.composer_drafts.apply_changes(changes)?;
                Ok(ResponsePayload::Ack)
            }
            Command::StoreBlob { mime_type, bytes } => {
                let reference = self
                    .task_store
                    .blobs()
                    .store_image_bytes(&mime_type, &bytes)?;
                let path = self
                    .task_store
                    .blobs()
                    .path_for(&reference)
                    .ok_or_else(|| anyhow!("stored blob has no daemon path"))?;
                Ok(ResponsePayload::BlobStored { reference, path })
            }
            Command::ImportAttachment { name, upload } => Ok(ResponsePayload::AttachmentStored {
                attachment: self.attachments.import(&name, upload)?,
            }),
            Command::ImportPathAttachment { path } => Ok(ResponsePayload::AttachmentStored {
                attachment: self.attachments.import_path(&path)?,
            }),
            Command::ReadBlob { reference } => {
                let path = self
                    .task_store
                    .blobs()
                    .path_for(&reference)
                    .ok_or_else(|| anyhow!("invalid blob reference"))?;
                Ok(ResponsePayload::BlobData {
                    bytes: std::fs::read(path)?,
                })
            }
            Command::ReadAttachment { reference, path } => Ok(ResponsePayload::BlobData {
                bytes: self.attachments.read_file(&reference, &path)?,
            }),
            Command::SweepBlobs => {
                self.task_store.blob_sweep()();
                Ok(ResponsePayload::Ack)
            }
            Command::ForkSessionFromResponse { turn_count } => {
                let (session, checkpoint_warning) =
                    self.fork_session_from_response(session_id, turn_count)?;
                Ok(ResponsePayload::SessionForked {
                    session,
                    checkpoint_warning,
                })
            }
            Command::RewindSessionToMessage { turn_count } => {
                let (session, cleanup_warning) =
                    self.rewind_session_to_message(session_id, turn_count)?;
                Ok(ResponsePayload::SessionRewound {
                    session,
                    cleanup_warning,
                })
            }
            Command::ForkProviderSession { request } => {
                Ok(ResponsePayload::ProviderSessionForked {
                    result: fork_provider_session(request)?,
                })
            }
            Command::Workspace {
                operation:
                    WorkspaceOperation::CaptureTurn {
                        cwd,
                        session_id,
                        turn_count,
                    },
            } => Ok(ResponsePayload::Workspace {
                result: WorkspaceResult::Checkpoint {
                    checkpoint: self.capture_turn_checkpoint(cwd, session_id, turn_count)?,
                },
            }),
            Command::Workspace { operation } => Ok(ResponsePayload::Workspace {
                result: crate::workspace::execute(operation)?,
            }),
            Command::OpenTerminal { cwd, cols, rows } => {
                let terminal = self.open_terminal(&cwd, cols, rows, events)?;
                let previous = self
                    .terminals
                    .lock()
                    .insert(session_id, (runtime_id, terminal));
                drop(previous);
                Ok(ResponsePayload::Ack)
            }
            Command::WriteTerminal { data } => {
                let terminals = self.terminals.lock();
                let (active_runtime_id, terminal) = terminals
                    .get(&session_id)
                    .ok_or_else(|| anyhow!("daemon terminal {session_id} is not running"))?;
                if *active_runtime_id != runtime_id {
                    bail!(
                        "daemon terminal {session_id} belongs to runtime {active_runtime_id}, not {runtime_id}"
                    );
                }
                terminal.write(data)?;
                Ok(ResponsePayload::Ack)
            }
            Command::ResizeTerminal { cols, rows } => {
                let terminals = self.terminals.lock();
                let (active_runtime_id, terminal) = terminals
                    .get(&session_id)
                    .ok_or_else(|| anyhow!("daemon terminal {session_id} is not running"))?;
                if *active_runtime_id != runtime_id {
                    bail!(
                        "daemon terminal {session_id} belongs to runtime {active_runtime_id}, not {runtime_id}"
                    );
                }
                terminal.resize(cols, rows);
                Ok(ResponsePayload::Ack)
            }
            Command::CloseTerminal => {
                let removed = {
                    let mut terminals = self.terminals.lock();
                    if let Some((active_runtime_id, _)) = terminals.get(&session_id) {
                        if *active_runtime_id != runtime_id {
                            bail!(
                                "daemon terminal {session_id} belongs to runtime {active_runtime_id}, not {runtime_id}"
                            );
                        }
                    }
                    terminals.remove(&session_id)
                };
                drop(removed);
                Ok(ResponsePayload::Ack)
            }
            Command::Start { options } => {
                let _cleanup = self.artifact_cleanup_gate.lock();
                let gate = self.task_start_gate(session_id);
                let _guard = gate.lock();
                anyhow::ensure!(
                    !self.removed_session_ids.lock().contains(&session_id),
                    "This task was removed"
                );
                anyhow::ensure!(
                    self.teams.binding_for_task(session_id)?.is_none(),
                    "Team tasks require the Teams execution adapter; solo launch is disabled"
                );
                let provider = decode_enum(&options.provider)?;
                // Fail before stopping the previous process if the account is gone.
                let account_home =
                    crate::accounts::home(&self.settings.get(), provider, options.account_id)?;
                let previous = self.sessions.lock().remove(&session_id);
                drop(previous);
                let options = DriverStartOptions {
                    binary: options.binary,
                    cwd: options.cwd,
                    mode: decode_enum(&options.mode)?,
                    model: options.model,
                    reasoning_effort: options.reasoning_effort,
                    service_tier: options.service_tier,
                    context_window: options.context_window,
                    agent_preset: options.agent_preset,
                    computer_use_enabled: options.computer_use_enabled,
                    provider_cursor: options
                        .provider_cursor
                        .map(serde_json::from_value)
                        .transpose()
                        .context("daemon received an invalid provider cursor")?,
                    account_home,
                };
                let (wake, _wake_events) = smol::channel::bounded(1);
                let (event_sender, event_receiver) = driver::event_channel(wake);
                let project_id = self
                    .task_state
                    .lock()
                    .sessions
                    .iter()
                    .find(|s| s.id == session_id)
                    .map(|s| s.project_id);
                let account_scope = waku_credentials::cloud::status()?.workspace_id;
                let workspace = project_id.map(|project_id| driver::WorkspaceContext {
                    account_scope: account_scope.clone(),
                    task_id: session_id,
                    project_id,
                    control_path: self.control.path(),
                    settings_path: self.settings.path(),
                    mode: options.mode,
                    usage_only: false,
                });
                let handle =
                    driver::start_local_with_workspace(provider, options, event_sender, workspace)?;
                let supports_steer = handle.supports_steer();
                std::thread::Builder::new()
                    .name(format!("waku-daemon-events-{session_id}"))
                    .spawn(move || {
                        while let Ok(event) = event_receiver.recv() {
                            let wire = event_to_wire(event).unwrap_or_else(|error| {
                                WireDriverEvent::new(
                                    "error",
                                    Value::String(format!(
                                        "could not encode daemon event: {error}"
                                    )),
                                )
                            });
                            if events.send(wire).is_err() {
                                break;
                            }
                        }
                    })
                    .context("could not start daemon event forwarding thread")?;
                self.sessions
                    .lock()
                    .insert(session_id, (runtime_id, handle));
                Ok(ResponsePayload::Started { supports_steer })
            }
            Command::CloseSession => {
                if self.teams.binding_for_task(session_id)?.is_some() {
                    return Ok(ResponsePayload::Ack);
                }
                let removed = {
                    let mut sessions = self.sessions.lock();
                    sessions
                        .get(&session_id)
                        .is_some_and(|(active_runtime_id, _)| *active_runtime_id == runtime_id)
                        .then(|| sessions.remove(&session_id))
                        .flatten()
                };
                drop(removed);
                Ok(ResponsePayload::Ack)
            }
            command => {
                if matches!(&command, Command::Cancel) {
                    if let Some(binding) = self.teams.binding_for_task(session_id)? {
                        anyhow::ensure!(
                            self.team_runtime.runtime(session_id) == Some(runtime_id),
                            "Team runtime changed; attach before canceling"
                        );
                        let run = self.teams.snapshot(binding.run_id)?;
                        if run.status == waku_protocol::teams::TeamRunStatus::Active {
                            self.teams
                                .stop(run.id, run.revision, crate::model::unix_time())?;
                        }
                        self.team_runtime.cancel_run(binding.run_id);
                        return Ok(ResponsePayload::Ack);
                    }
                }
                anyhow::ensure!(
                    self.teams.binding_for_task(session_id)?.is_none(),
                    "Team tasks require the Teams execution adapter"
                );
                let driver = {
                    let sessions = self.sessions.lock();
                    let (active_runtime_id, driver) = sessions
                        .get(&session_id)
                        .ok_or_else(|| anyhow!("daemon session {session_id} is not running"))?;
                    if *active_runtime_id != runtime_id {
                        bail!(
                            "daemon session {session_id} belongs to runtime {active_runtime_id}, not {runtime_id}"
                        );
                    }
                    driver.clone()
                };
                if matches!(&command, Command::Cancel) {
                    driver.cancel();
                    for run in self
                        .teams
                        .stop_source_runs(session_id, crate::model::unix_time())?
                    {
                        self.team_runtime.cancel_run(run);
                    }
                    return Ok(ResponsePayload::Ack);
                }
                if let Command::Prompt {
                    prompt,
                    turn_id,
                    message_id,
                } = &command
                {
                    // Publish the submission into the runtime's event stream
                    // before the provider can start the turn. Every attached
                    // client mirrors the user message and its turn from this
                    // event, so the submitting client's own save is no longer
                    // the only record of the prompt — a follower that only
                    // knew the provider's `turnStarted` used to persist a
                    // projection without it, erasing the message for everyone.
                    events.send(event_to_wire(DriverEvent::PromptSubmitted {
                        message: prompt.clone(),
                        turn_id: turn_id.unwrap_or_else(Uuid::new_v4),
                        message_id: message_id.unwrap_or_else(Uuid::new_v4),
                    })?)?;
                }
                handle_driver_command(&driver, command)
            }
        }
    }

    fn shutdown(&self) {
        if let Some(owner) = &self.gateway_owner {
            owner.shutdown();
        }
        self.team_runtime.shutdown();
        let sessions = std::mem::take(&mut *self.sessions.lock());
        drop(sessions);
        let terminals = std::mem::take(&mut *self.terminals.lock());
        drop(terminals);
    }
}

fn session_projection_precedes(
    existing: &AgentSession,
    incoming: &AgentSession,
    active_runtime_id: Option<Uuid>,
) -> bool {
    let existing_cursor = existing.runtime_event_cursor;
    let incoming_cursor = incoming.runtime_event_cursor;
    if let Some(active_runtime_id) = active_runtime_id {
        let existing_is_active =
            existing_cursor.is_some_and(|cursor| cursor.runtime_id == active_runtime_id);
        let incoming_is_active =
            incoming_cursor.is_some_and(|cursor| cursor.runtime_id == active_runtime_id);
        if existing_is_active != incoming_is_active {
            return existing_is_active;
        }
    }
    match (existing_cursor, incoming_cursor) {
        (Some(existing), Some(incoming))
            if existing.runtime_id == incoming.runtime_id && existing.epoch == incoming.epoch =>
        {
            incoming.sequence < existing.sequence
        }
        (Some(_), None) if existing.status.is_busy() => true,
        _ => incoming.updated_at < existing.updated_at,
    }
}

fn merge_stale_session_metadata(existing: &mut AgentSession, incoming: AgentSession) {
    if incoming.updated_at >= existing.updated_at {
        existing.title = incoming.title;
        existing.project_id = incoming.project_id;
        existing.workspace = incoming.workspace;
        existing.provider = incoming.provider;
        existing.model = incoming.model;
        existing.runtime_mode = incoming.runtime_mode;
        existing.reasoning_effort = incoming.reasoning_effort;
        existing.service_tier = incoming.service_tier;
        existing.context_window = incoming.context_window;
        existing.agent_preset = incoming.agent_preset;
        existing.updated_at = incoming.updated_at;
        existing.last_reply_at = incoming.last_reply_at.or(existing.last_reply_at);
    }
    for queued in incoming.queued_messages {
        if !existing
            .queued_messages
            .iter()
            .any(|candidate| candidate.id == queued.id)
        {
            existing.queued_messages.push(queued);
        }
    }
}

/// Ending checkpoints are produced and stored by the daemon. A second client
/// may still save a projection created just before capture completed; never
/// let that stale projection erase the canonical Git snapshot.
fn preserve_daemon_checkpoints(existing: &AgentSession, incoming: &mut AgentSession) {
    for turn in &mut incoming.turns {
        let Some(checkpoint) = existing
            .turns
            .iter()
            .find(|candidate| candidate.turn_count == turn.turn_count)
            .and_then(|candidate| candidate.checkpoint.as_ref())
            .filter(|checkpoint| {
                matches!(
                    checkpoint.status,
                    CheckpointStatus::Ready | CheckpointStatus::Unavailable
                )
            })
        else {
            continue;
        };
        turn.checkpoint = Some(checkpoint.clone());
    }
}

impl WakuBackend {
    /// Fork a response using only daemon-host state.
    ///
    /// A browser must never reconstruct or persist this operation itself:
    /// provider-native sessions, checkpoint refs, and the task database all
    /// belong to the daemon and may be on another machine.
    fn fork_session_from_response(
        &self,
        session_id: Uuid,
        turn_count: usize,
    ) -> anyhow::Result<(AgentSession, Option<String>)> {
        let (source, cwd, fork_title) = {
            let mut state = self.task_state.lock();
            let source_index = state
                .sessions
                .iter()
                .position(|session| session.id == session_id)
                .ok_or_else(|| anyhow!("the source task is unavailable"))?;
            self.task_store
                .hydrate(&mut state.sessions[source_index])
                .context("could not load the source task")?;
            let source = state.sessions[source_index].clone();
            let project = state
                .projects
                .iter()
                .find(|project| project.id == source.project_id)
                .ok_or_else(|| anyhow!("the source task project is unavailable"))?;
            let cwd = source.workspace.path().unwrap_or(&project.path).to_owned();
            let fork_title = next_response_fork_title(
                source.display_title(),
                state
                    .sessions
                    .iter()
                    .filter(|session| session.project_id == source.project_id)
                    .map(AgentSession::display_title),
            );
            (source, cwd, fork_title)
        };

        validate_response_fork(&source, turn_count)?;
        let provider_turn_count = source
            .turns
            .iter()
            .take(turn_count)
            .filter(|turn| turn.provider_turn_started)
            .count();
        let turns_to_remove = source.provider_turns_after(turn_count);
        let (provider_cursor, message_ids) = self.fork_provider_response(
            &source,
            &cwd,
            &fork_title,
            turn_count,
            provider_turn_count,
            turns_to_remove,
        )?;
        let mut forked = source
            .fork_through_turn(turn_count, provider_cursor, &fork_title)
            .ok_or_else(|| anyhow!("the selected response cannot be copied"))?;
        if !message_ids.is_empty() {
            for turn in &mut forked.turns {
                if let Some(message_id) = turn.provider_resume_at.as_mut()
                    && let Some(remapped) = message_ids.get(message_id)
                {
                    *message_id = remapped.clone();
                }
            }
        }

        let fork_id = forked.id;
        for turn in &mut forked.turns {
            if let Some(checkpoint) = turn.checkpoint.as_mut() {
                checkpoint.git_ref =
                    crate::checkpoint::checkpoint_ref(fork_id, checkpoint.turn_count);
            }
        }
        let checkpoint_warning =
            crate::checkpoint::copy_session_refs(&cwd, source.id, fork_id, turn_count)
                .err()
                .map(|error| error.to_string());

        let mut pinned: HashSet<Uuid> = self.sessions.lock().keys().copied().collect();
        let mut state = self.task_state.lock();
        state.push_session(forked.clone());
        if let Err(error) = self.task_store.save(&mut state) {
            state.sessions.retain(|session| session.id != fork_id);
            let _ = crate::checkpoint::delete_all_session_refs(&cwd, fork_id);
            return Err(error).context("could not save the forked task");
        }
        pinned.extend(self.team_runtime.pinned());
        trim_resident_transcripts(&mut state, &pinned);
        Ok((forked, checkpoint_warning))
    }

    /// Restore the daemon-host worktree, provider conversation, and stored
    /// transcript to immediately before one user turn.
    fn rewind_session_to_message(
        &self,
        session_id: Uuid,
        turn_count: usize,
    ) -> anyhow::Result<(AgentSession, Option<String>)> {
        let (source, cwd) = {
            let mut state = self.task_state.lock();
            let source_index = state
                .sessions
                .iter()
                .position(|session| session.id == session_id)
                .ok_or_else(|| anyhow!("the task is unavailable"))?;
            self.task_store
                .hydrate(&mut state.sessions[source_index])
                .context("could not load the task")?;
            let source = state.sessions[source_index].clone();
            let project = state
                .projects
                .iter()
                .find(|project| project.id == source.project_id)
                .ok_or_else(|| anyhow!("the task project is unavailable"))?;
            let cwd = source.workspace.path().unwrap_or(&project.path).to_owned();
            (source, cwd)
        };
        validate_message_rewind(&source, turn_count)?;

        // Resolve the executable before touching the worktree. Even native
        // transcript operations are immediately followed by a replacement
        // prompt, so accepting a rewind that cannot resume would strand the
        // user at a provider state the UI cannot continue.
        let binary = self.provider_binary(source.provider)?;
        let retained_turn_count = turn_count.saturating_sub(1);
        let previous_turn_count = source.turns.len();
        let rollback_turns = source.provider_turns_after(retained_turn_count);
        let provider_turn_count = source
            .turns
            .iter()
            .take(retained_turn_count)
            .filter(|turn| turn.provider_turn_started)
            .count();
        let provider_resume_at = retained_turn_count
            .checked_sub(1)
            .and_then(|index| source.turns.get(index))
            .and_then(|turn| turn.provider_resume_at.clone());

        let turn_start_ref = crate::checkpoint::turn_start_ref(session_id, turn_count);
        let retained_ref = crate::checkpoint::checkpoint_ref(session_id, retained_turn_count);
        let restore_ref = if crate::checkpoint::has_ref(&cwd, &turn_start_ref) {
            turn_start_ref
        } else {
            retained_ref
        };
        if !crate::checkpoint::has_ref(&cwd, &restore_ref) {
            bail!("the checkpoint before this message is unavailable");
        }

        let safety_ref = format!("refs/waku/revert-backup-{session_id}-{}", Uuid::new_v4());
        crate::checkpoint::capture_ref(&cwd, &safety_ref)
            .context("could not create a rewind safety snapshot")?;
        if let Err(error) = crate::checkpoint::restore_ref(&cwd, &restore_ref) {
            return Err(restore_rewind_safety(
                &cwd,
                &safety_ref,
                "could not restore the selected checkpoint",
                error,
            ));
        }

        let provider_rewind = self.rewind_provider_response(
            &source,
            &cwd,
            &binary,
            retained_turn_count,
            rollback_turns,
            provider_turn_count,
            provider_resume_at,
        );
        let (provider_cursor, message_ids, reset_native_session) = match provider_rewind {
            Ok(result) => result,
            Err(error) => {
                return Err(restore_rewind_safety(
                    &cwd,
                    &safety_ref,
                    "the provider rejected the rewind",
                    error,
                ));
            }
        };

        let _ = crate::checkpoint::delete_ref(&cwd, &safety_ref);
        let cleanup_warning = crate::checkpoint::delete_turn_refs_after(
            &cwd,
            session_id,
            retained_turn_count,
            previous_turn_count,
        )
        .err()
        .map(|error| error.to_string());

        // Every provider resumes from the newly stored cursor on the next
        // prompt. Dropping a resident source driver also prevents its late
        // events from racing the rewound transcript.
        let removed = self.sessions.lock().remove(&session_id);
        drop(removed);

        let mut rewound = source.clone();
        if !message_ids.is_empty() {
            for turn in rewound.turns.iter_mut().take(retained_turn_count) {
                if let Some(remapped) = turn
                    .provider_resume_at
                    .as_ref()
                    .and_then(|message_id| message_ids.get(message_id))
                    .cloned()
                {
                    turn.provider_resume_at = Some(remapped);
                }
            }
        }
        if reset_native_session {
            rewound.provider_cursor = None;
        } else if let Some(cursor) = provider_cursor {
            rewound.provider_cursor = Some(cursor);
        }
        rewound.truncate_after_turn(retained_turn_count);
        rewound.status = SessionStatus::Idle;

        let mut pinned: HashSet<Uuid> = self.sessions.lock().keys().copied().collect();
        let mut state = self.task_state.lock();
        let existing = state
            .sessions
            .iter_mut()
            .find(|session| session.id == session_id)
            .ok_or_else(|| anyhow!("the task was removed while it was being rewound"))?;
        *existing = rewound.clone();
        state.mark_session_dirty(session_id);
        self.task_store
            .save(&mut state)
            .context("could not save the rewound task")?;
        pinned.extend(self.team_runtime.pinned());
        trim_resident_transcripts(&mut state, &pinned);
        Ok((rewound, cleanup_warning))
    }

    fn fork_provider_response(
        &self,
        source: &AgentSession,
        cwd: &Path,
        fork_title: &str,
        turn_count: usize,
        provider_turn_count: usize,
        turns_to_remove: usize,
    ) -> anyhow::Result<(ProviderResumeCursor, HashMap<String, String>)> {
        match source.provider {
            ProviderKind::Claude => {
                let Some(ProviderResumeCursor::Claude { session_id, .. }) =
                    source.provider_cursor.as_ref()
                else {
                    bail!("Claude's native session is unavailable");
                };
                let resume_at = source
                    .turns
                    .get(turn_count.saturating_sub(1))
                    .and_then(|turn| turn.provider_resume_at.clone());
                let fork = fork_provider_session(ProviderSessionForkRequest::Claude {
                    session_id: session_id.clone(),
                    resume_at,
                    turn_count: provider_turn_count,
                    title: fork_title.to_owned(),
                })?;
                Ok((fork.cursor, fork.message_ids))
            }
            ProviderKind::Codex
            | ProviderKind::DeepSeek
            | ProviderKind::OhMyPi
            | ProviderKind::Pi => Ok((
                self.fork_response_with_driver(source, cwd, turns_to_remove)?,
                HashMap::new(),
            )),
            ProviderKind::Cursor => {
                let fork = fork_provider_session(ProviderSessionForkRequest::Cursor {
                    source: source.clone(),
                    turn_count,
                })?;
                Ok((fork.cursor, HashMap::new()))
            }
            ProviderKind::Amp => {
                let Some(ProviderResumeCursor::Amp {
                    thread_id,
                    fork_context,
                }) = source.provider_cursor.as_ref()
                else {
                    bail!("Amp's native thread is unavailable");
                };
                let fork = fork_provider_session(ProviderSessionForkRequest::Amp {
                    binary: self.provider_binary(ProviderKind::Amp)?,
                    cwd: cwd.to_owned(),
                    thread_id: thread_id.clone(),
                    fork_context: fork_context.clone(),
                    turn_count: provider_turn_count,
                })?;
                Ok((fork.cursor, HashMap::new()))
            }
            ProviderKind::OpenCode => {
                let Some(ProviderResumeCursor::OpenCode { session_id }) =
                    source.provider_cursor.as_ref()
                else {
                    bail!("OpenCode's native session is unavailable");
                };
                let fork = fork_provider_session(ProviderSessionForkRequest::OpenCode {
                    binary: self.provider_binary(ProviderKind::OpenCode)?,
                    cwd: cwd.to_owned(),
                    session_id: session_id.clone(),
                    turn_count: provider_turn_count,
                })?;
                Ok((fork.cursor, HashMap::new()))
            }
            ProviderKind::OpenCode2 => {
                let Some(ProviderResumeCursor::OpenCode2 { session_id, .. }) =
                    source.provider_cursor.as_ref()
                else {
                    bail!("OpenCode 2's native session is unavailable");
                };
                // No cwd: a v2 session carries its own `location`, so there is
                // no server working directory to fork against.
                let fork = fork_provider_session(ProviderSessionForkRequest::OpenCode2 {
                    binary: self.provider_binary(ProviderKind::OpenCode2)?,
                    session_id: session_id.clone(),
                    turn_count: provider_turn_count,
                })?;
                Ok((fork.cursor, HashMap::new()))
            }
            ProviderKind::Grok => {
                let Some(ProviderResumeCursor::Grok { session_id }) =
                    source.provider_cursor.as_ref()
                else {
                    bail!("Grok Build's native session is unavailable");
                };
                let fork = fork_provider_session(ProviderSessionForkRequest::Grok {
                    binary: self.provider_binary(ProviderKind::Grok)?,
                    cwd: cwd.to_owned(),
                    session_id: session_id.clone(),
                    turn_count: provider_turn_count,
                })?;
                Ok((fork.cursor, HashMap::new()))
            }
            // Unreachable through the UI, which hides branching for providers
            // that answer `supports_conversation_fork` with false.
            ProviderKind::Antigravity
            | ProviderKind::Fx
            | ProviderKind::Kimi
            | ProviderKind::Nebius => {
                bail!(
                    "{} cannot branch a conversation at a turn",
                    source.provider.display_name()
                )
            }
        }
    }

    fn fork_response_with_driver(
        &self,
        source: &AgentSession,
        cwd: &Path,
        turns_to_remove: usize,
    ) -> anyhow::Result<ProviderResumeCursor> {
        if let Some(driver) = self
            .sessions
            .lock()
            .get(&source.id)
            .map(|(_, driver)| driver.clone())
        {
            return driver.fork(turns_to_remove);
        }

        match source.provider {
            ProviderKind::Codex
                if !matches!(
                    source.provider_cursor.as_ref(),
                    Some(ProviderResumeCursor::Codex { .. })
                ) =>
            {
                bail!("Codex's native thread is unavailable");
            }
            ProviderKind::DeepSeek
                if !matches!(
                    source.provider_cursor.as_ref(),
                    Some(ProviderResumeCursor::DeepSeek { .. })
                ) =>
            {
                bail!("DeepSeek Harness's native session is unavailable");
            }
            ProviderKind::Pi
                if !matches!(
                    source.provider_cursor.as_ref(),
                    Some(ProviderResumeCursor::Pi {
                        session_file: Some(_),
                        ..
                    })
                ) =>
            {
                bail!("Pi's native session file is unavailable");
            }
            ProviderKind::OhMyPi
                if !matches!(
                    source.provider_cursor.as_ref(),
                    Some(ProviderResumeCursor::OhMyPi {
                        session_file: Some(_),
                        ..
                    })
                ) =>
            {
                bail!("Oh My Pi's native session file is unavailable");
            }
            _ => {}
        }

        let (wake, _wake_events) = smol::channel::bounded(1);
        let (event_sender, _event_receiver) = driver::event_channel(wake);
        let driver = driver::start_local(
            source.provider,
            DriverStartOptions {
                binary: self.provider_binary(source.provider)?,
                cwd: cwd.to_owned(),
                mode: source.runtime_mode,
                model: source.model.clone(),
                reasoning_effort: source.reasoning_effort.clone(),
                service_tier: source.service_tier.clone(),
                context_window: source.context_window.clone(),
                agent_preset: source.agent_preset.clone(),
                computer_use_enabled: false,
                provider_cursor: source.provider_cursor.clone(),
                account_home: self.account_home(source)?,
            },
            event_sender,
        )?;
        driver.fork(turns_to_remove)
    }

    #[allow(clippy::too_many_arguments)]
    fn rewind_provider_response(
        &self,
        source: &AgentSession,
        cwd: &Path,
        binary: &Path,
        retained_turn_count: usize,
        rollback_turns: usize,
        provider_turn_count: usize,
        provider_resume_at: Option<String>,
    ) -> anyhow::Result<(Option<ProviderResumeCursor>, HashMap<String, String>, bool)> {
        if rollback_turns == 0 {
            return Ok((None, HashMap::new(), false));
        }
        let reset_native_session = retained_turn_count == 0
            && matches!(
                source.provider,
                ProviderKind::Claude | ProviderKind::Cursor | ProviderKind::Grok
            );
        if reset_native_session {
            return Ok((None, HashMap::new(), true));
        }

        match source.provider {
            ProviderKind::Claude => {
                let Some(ProviderResumeCursor::Claude { session_id, .. }) =
                    source.provider_cursor.as_ref()
                else {
                    bail!("Claude's native session is unavailable");
                };
                let fork = fork_provider_session(ProviderSessionForkRequest::Claude {
                    session_id: session_id.clone(),
                    resume_at: provider_resume_at,
                    turn_count: provider_turn_count,
                    title: format!("{} (rewind)", source.display_title()),
                })?;
                Ok((Some(fork.cursor), fork.message_ids, false))
            }
            ProviderKind::OpenCode => {
                let cursor = if let Some(driver) = self
                    .sessions
                    .lock()
                    .get(&source.id)
                    .map(|(_, driver)| driver.clone())
                {
                    driver
                        .rollback(rollback_turns)?
                        .ok_or_else(|| anyhow!("OpenCode returned no rewound-session cursor"))?
                } else {
                    let Some(ProviderResumeCursor::OpenCode { session_id }) =
                        source.provider_cursor.as_ref()
                    else {
                        bail!("OpenCode's native session is unavailable");
                    };
                    fork_provider_session(ProviderSessionForkRequest::OpenCode {
                        binary: binary.to_owned(),
                        cwd: cwd.to_owned(),
                        session_id: session_id.clone(),
                        turn_count: provider_turn_count,
                    })?
                    .cursor
                };
                Ok((Some(cursor), HashMap::new(), false))
            }
            ProviderKind::OpenCode2 => {
                let cursor = if let Some(driver) = self
                    .sessions
                    .lock()
                    .get(&source.id)
                    .map(|(_, driver)| driver.clone())
                {
                    driver
                        .rollback(rollback_turns)?
                        .ok_or_else(|| anyhow!("OpenCode 2 returned no rewound-session cursor"))?
                } else {
                    let Some(ProviderResumeCursor::OpenCode2 { session_id, .. }) =
                        source.provider_cursor.as_ref()
                    else {
                        bail!("OpenCode 2's native session is unavailable");
                    };
                    fork_provider_session(ProviderSessionForkRequest::OpenCode2 {
                        binary: binary.to_owned(),
                        session_id: session_id.clone(),
                        turn_count: provider_turn_count,
                    })?
                    .cursor
                };
                Ok((Some(cursor), HashMap::new(), false))
            }
            ProviderKind::Amp => {
                let Some(ProviderResumeCursor::Amp {
                    thread_id,
                    fork_context,
                }) = source.provider_cursor.as_ref()
                else {
                    bail!("Amp's native thread is unavailable");
                };
                let cursor = fork_provider_session(ProviderSessionForkRequest::Amp {
                    binary: binary.to_owned(),
                    cwd: cwd.to_owned(),
                    thread_id: thread_id.clone(),
                    fork_context: fork_context.clone(),
                    turn_count: provider_turn_count,
                })?
                .cursor;
                Ok((Some(cursor), HashMap::new(), false))
            }
            ProviderKind::Cursor => {
                let cursor = fork_provider_session(ProviderSessionForkRequest::Cursor {
                    source: source.clone(),
                    turn_count: retained_turn_count,
                })?
                .cursor;
                Ok((Some(cursor), HashMap::new(), false))
            }
            ProviderKind::Grok => {
                let Some(ProviderResumeCursor::Grok { session_id }) =
                    source.provider_cursor.as_ref()
                else {
                    bail!("Grok Build's native session is unavailable");
                };
                let cursor = fork_provider_session(ProviderSessionForkRequest::Grok {
                    binary: binary.to_owned(),
                    cwd: cwd.to_owned(),
                    session_id: session_id.clone(),
                    turn_count: provider_turn_count,
                })?
                .cursor;
                Ok((Some(cursor), HashMap::new(), false))
            }
            ProviderKind::Codex
            | ProviderKind::DeepSeek
            | ProviderKind::OhMyPi
            | ProviderKind::Pi => Ok((
                self.rollback_response_with_driver(source, cwd, binary, rollback_turns)?,
                HashMap::new(),
                false,
            )),
            // Unreachable through the UI, which hides rewinding for providers
            // that answer `supports_conversation_rollback` with false.
            ProviderKind::Antigravity
            | ProviderKind::Fx
            | ProviderKind::Kimi
            | ProviderKind::Nebius => {
                bail!(
                    "{} cannot rewind a conversation to a turn",
                    source.provider.display_name()
                )
            }
        }
    }

    fn rollback_response_with_driver(
        &self,
        source: &AgentSession,
        cwd: &Path,
        binary: &Path,
        rollback_turns: usize,
    ) -> anyhow::Result<Option<ProviderResumeCursor>> {
        if let Some(driver) = self
            .sessions
            .lock()
            .get(&source.id)
            .map(|(_, driver)| driver.clone())
        {
            return driver.rollback(rollback_turns);
        }

        let (wake, _wake_events) = smol::channel::bounded(1);
        let (event_sender, _event_receiver) = driver::event_channel(wake);
        let driver = driver::start_local(
            source.provider,
            DriverStartOptions {
                binary: binary.to_owned(),
                cwd: cwd.to_owned(),
                mode: source.runtime_mode,
                model: source.model.clone(),
                reasoning_effort: source.reasoning_effort.clone(),
                service_tier: source.service_tier.clone(),
                context_window: source.context_window.clone(),
                agent_preset: source.agent_preset.clone(),
                computer_use_enabled: false,
                provider_cursor: source.provider_cursor.clone(),
                account_home: self.account_home(source)?,
            },
            event_sender,
        )?;
        driver.rollback(rollback_turns)
    }

    fn account_home(&self, session: &AgentSession) -> anyhow::Result<Option<PathBuf>> {
        crate::accounts::home(&self.settings.get(), session.provider, session.account_id)
    }

    /// The changed board, after waking whichever agent it concerns.
    fn board_changed(&self) -> anyhow::Result<ResponsePayload> {
        self.team_runtime.tasks_changed();
        self.team_runtime.wake();
        Ok(ResponsePayload::Board {
            board: self.control.board(None, crate::model::unix_time())?,
        })
    }

    fn project_path(&self, id: Uuid) -> anyhow::Result<PathBuf> {
        self.task_state
            .lock()
            .projects
            .iter()
            .find(|project| project.id == id)
            .map(|project| project.path.clone())
            .context("Choose a project that is open in Ion")
    }

    /// Refuse a team, workflow or routine this computer cannot run yet.
    fn check_ready(&self, project: Uuid, definition: Uuid) -> anyhow::Result<()> {
        let records = self.control.load()?.records;
        self.check_agents_ready(project, &crate::readiness::agents_of(&records, definition))
    }
    /// The same for one agent. A task without an owner is the user's own work.
    fn check_agent_ready(&self, project: Uuid, agent: Option<Uuid>) -> anyhow::Result<()> {
        let Some(id) = agent else {
            return Ok(());
        };
        let records = self.control.load()?.records;
        let agents: Vec<_> = records
            .iter()
            .filter_map(|record| match record {
                waku_protocol::control::ControlRecord::Agent(agent) if agent.id == id => {
                    Some(agent)
                }
                _ => None,
            })
            .collect();
        self.check_agents_ready(project, &agents)
    }
    fn check_agents_ready(
        &self,
        project: Uuid,
        agents: &[&waku_protocol::control::AgentProfile],
    ) -> anyhow::Result<()> {
        ensure_shell_environment();
        crate::readiness::check(&self.settings.get(), &self.project_path(project)?, agents)
    }

    /// One plain question to an installed harness: it may read, not act.
    fn text_options(
        &self,
        provider: ProviderKind,
        account_id: Option<Uuid>,
        model: Option<String>,
    ) -> anyhow::Result<DriverStartOptions> {
        let settings = self.settings.get();
        anyhow::ensure!(
            !settings.disabled_providers.contains(&provider),
            "{} is turned off in Settings. Choose another harness",
            provider.display_name()
        );
        Ok(DriverStartOptions {
            // Ion's own agent has no program to start.
            binary: if provider == ProviderKind::Nebius {
                PathBuf::new()
            } else {
                self.provider_binary(provider)?
            },
            account_home: crate::accounts::home(&settings, provider, account_id)?,
            cwd: PathBuf::new(),
            mode: crate::model::RuntimeMode::Ask,
            model,
            reasoning_effort: None,
            service_tier: None,
            context_window: None,
            agent_preset: None,
            computer_use_enabled: false,
            provider_cursor: None,
        })
    }

    fn model_servers(&self) -> ResponsePayload {
        ResponsePayload::ModelServers {
            servers: crate::model_servers::statuses(&self.settings.get()),
        }
    }

    fn harness_accounts(&self) -> ResponsePayload {
        ResponsePayload::HarnessAccounts {
            accounts: crate::accounts::list(&self.settings.get(), &self.account_sign_ins),
        }
    }

    fn provider_binary(&self, provider: ProviderKind) -> anyhow::Result<PathBuf> {
        ensure_shell_environment();
        let settings = self.settings.get();
        let binary_override = settings
            .provider_binary_overrides
            .get(&provider)
            .map(String::as_str);
        crate::model::provider_probe(provider, binary_override)
            .path
            .ok_or_else(|| anyhow!("{} is not installed on the daemon", provider.display_name()))
    }
}

fn validate_message_rewind(source: &AgentSession, turn_count: usize) -> anyhow::Result<()> {
    if !matches!(source.status, SessionStatus::Idle | SessionStatus::Failed) {
        bail!("stop the task before editing a prior message");
    }
    let Some(turn) = source
        .turns
        .iter()
        .find(|turn| turn.turn_count == turn_count)
    else {
        bail!("the selected message is unavailable");
    };
    if !source.messages.iter().any(|message| {
        message.turn_id == Some(turn.id) && message.role == crate::model::MessageRole::User
    }) {
        bail!("the selected user message is unavailable");
    }
    let rollback_turns = source.provider_turns_after(turn_count.saturating_sub(1));
    if rollback_turns > 0 && source.provider_cursor.is_none() {
        bail!("the provider conversation is unavailable");
    }
    Ok(())
}

fn restore_rewind_safety(
    cwd: &Path,
    safety_ref: &str,
    context: &str,
    error: anyhow::Error,
) -> anyhow::Error {
    match crate::checkpoint::restore_ref(cwd, safety_ref) {
        Ok(()) => {
            let _ = crate::checkpoint::delete_ref(cwd, safety_ref);
            anyhow!("{context}: {error}; the original worktree was restored")
        }
        Err(restore_error) => anyhow!(
            "{context}: {error}; restoring the safety snapshot also failed: {restore_error}; snapshot: {safety_ref}"
        ),
    }
}

fn validate_response_fork(source: &AgentSession, turn_count: usize) -> anyhow::Result<()> {
    if !matches!(source.status, SessionStatus::Idle | SessionStatus::Failed) {
        bail!("stop the task before forking a response");
    }
    let cursor = source
        .provider_cursor
        .as_ref()
        .ok_or_else(|| anyhow!("the provider conversation is unavailable"))?;
    if cursor.provider() != source.provider {
        bail!("the provider conversation does not match this task");
    }
    if source
        .turns
        .get(turn_count.saturating_sub(1))
        .is_none_or(|turn| turn.turn_count != turn_count || !turn.provider_turn_started)
    {
        bail!("the selected response cannot be forked");
    }
    Ok(())
}

fn numbered_title_suffix(title: &str) -> Option<(&str, usize)> {
    let (base, suffix) = title.rsplit_once(" (")?;
    let number = suffix.strip_suffix(')')?.parse().ok()?;
    (!base.is_empty() && number >= 2).then_some((base, number))
}

fn next_response_fork_title<'a>(
    source_title: &str,
    existing_titles: impl IntoIterator<Item = &'a str>,
) -> String {
    let existing_titles = existing_titles.into_iter().collect::<Vec<_>>();
    let base = numbered_title_suffix(source_title)
        .filter(|(base, _)| existing_titles.iter().any(|title| title == base))
        .map_or(source_title, |(base, _)| base);
    let highest_number = existing_titles
        .iter()
        .filter_map(|title| {
            if *title == base {
                Some(1)
            } else {
                numbered_title_suffix(title)
                    .filter(|(candidate_base, _)| *candidate_base == base)
                    .map(|(_, number)| number)
            }
        })
        .max()
        .unwrap_or(1);
    format!("{base} ({})", highest_number.saturating_add(1).max(2))
}

fn fork_provider_session(
    request: ProviderSessionForkRequest,
) -> anyhow::Result<ProviderSessionFork> {
    use crate::model::ProviderResumeCursor;

    let (cursor, message_ids, source_resume_at) = match request {
        ProviderSessionForkRequest::Claude {
            session_id,
            resume_at,
            turn_count,
            title,
        } => {
            let source_resume_at = resume_at.map(Ok).unwrap_or_else(|| {
                crate::claude_session::message_id_for_turn(&session_id, turn_count)
            })?;
            let fork =
                crate::claude_session::fork_session_at(&session_id, &source_resume_at, &title)?;
            let fork_resume_at = fork
                .message_ids
                .get(&source_resume_at)
                .cloned()
                .ok_or_else(|| anyhow!("Claude fork did not include its target message"))?;
            (
                ProviderResumeCursor::Claude {
                    session_id: fork.session_id,
                    resume_at: Some(fork_resume_at),
                },
                fork.message_ids,
                Some(source_resume_at),
            )
        }
        ProviderSessionForkRequest::Amp {
            binary,
            cwd,
            thread_id,
            fork_context,
            turn_count,
        } => (
            crate::amp_session::fork_session_at_turn(
                &binary,
                &cwd,
                &thread_id,
                fork_context.as_deref(),
                turn_count,
            )?,
            HashMap::new(),
            None,
        ),
        ProviderSessionForkRequest::Cursor { source, turn_count } => (
            crate::cursor_session::fork_session_at_turn(&source, turn_count)?,
            HashMap::new(),
            None,
        ),
        ProviderSessionForkRequest::OpenCode {
            binary,
            cwd,
            session_id,
            turn_count,
        } => (
            crate::opencode_session::fork_session_at_turn(&binary, &cwd, &session_id, turn_count)?,
            HashMap::new(),
            None,
        ),
        ProviderSessionForkRequest::OpenCode2 {
            binary,
            session_id,
            turn_count,
        } => (
            crate::opencode2_session::fork_session_at_turn(&binary, &session_id, turn_count)?,
            HashMap::new(),
            None,
        ),
        ProviderSessionForkRequest::Grok {
            binary,
            cwd,
            session_id,
            turn_count,
        } => (
            crate::grok_session::fork_session_at_turn(&binary, &cwd, &session_id, turn_count)?,
            HashMap::new(),
            None,
        ),
    };
    Ok(ProviderSessionFork {
        cursor,
        message_ids,
        source_resume_at,
    })
}

fn handle_driver_command(
    driver: &DriverHandle,
    command: Command,
) -> anyhow::Result<ResponsePayload> {
    match command {
        Command::ListConnectedMobileDevices => {
            anyhow::bail!("connection presence is not a driver command")
        }
        Command::Prompt { prompt, .. } => driver.prompt(prompt),
        Command::Steer { prompt } => driver.steer(prompt),
        Command::Cancel => driver.cancel(),
        Command::CancelComputerUse => driver.cancel_computer_use(),
        Command::RefreshBackgroundWork => driver.refresh_background_work(),
        Command::StopBackgroundWork { key, control_id } => {
            driver.stop_background_work(
                serde_json::from_value(key).context("invalid background-work key")?,
                control_id,
            );
        }
        Command::Respond {
            request_id,
            option_id,
        } => driver.respond(request_id, option_id),
        Command::RespondUserInput {
            request_id,
            answers,
        } => driver.respond_user_input(request_id, answers),
        Command::Goal { operation } => driver.goal(operation),
        Command::RunComputerTool { request } => {
            driver.run_computer_tool(crate::computer_use::ComputerToolRequest {
                call_id: request.call_id,
                tool: request.tool,
                arguments: request.arguments,
            });
        }
        Command::RejectComputerTool { request, reason } => {
            driver.reject_computer_tool(
                crate::computer_use::ComputerToolRequest {
                    call_id: request.call_id,
                    tool: request.tool,
                    arguments: request.arguments,
                },
                reason,
            );
        }
        Command::ApplyOptions { options } => {
            return Ok(ResponsePayload::OptionsApplied {
                applied: driver.apply_options(SessionOptions {
                    mode: decode_enum(&options.mode)?,
                    model: options.model,
                    reasoning_effort: options.reasoning_effort,
                    service_tier: options.service_tier,
                    context_window: options.context_window,
                }),
            });
        }
        Command::Rollback { turns } => {
            let cursor = driver
                .rollback(turns)?
                .map(serde_json::to_value)
                .transpose()?;
            return Ok(ResponsePayload::Cursor { cursor });
        }
        Command::Fork { turns_to_remove } => {
            let cursor = Some(serde_json::to_value(driver.fork(turns_to_remove)?)?);
            return Ok(ResponsePayload::Cursor { cursor });
        }
        Command::AttachSession
        | Command::Start { .. }
        | Command::GetSettings
        | Command::UpdateSettings { .. }
        | Command::ListModelServers
        | Command::SaveModelServer { .. }
        | Command::RemoveModelServer { .. }
        | Command::ListHarnessAccounts
        | Command::LoadBoard { .. }
        | Command::SaveGoal { .. }
        | Command::RemoveGoal { .. }
        | Command::SaveBoardTask { .. }
        | Command::MoveBoardTask { .. }
        | Command::CreateProject { .. }
        | Command::StartAgency { .. }
        | Command::OpenNextStage { .. }
        | Command::PauseAgency { .. }
        | Command::SetAgencyAutonomy { .. }
        | Command::EndAgency { .. }
        | Command::StopBoardTask { .. }
        | Command::RemoveBoardTask { .. }
        | Command::PauseAgent { .. }
        | Command::ReassignAgentTasks { .. }
        | Command::SaveWorkBudget { .. }
        | Command::OverrideWorkBudget { .. }
        | Command::SaveHarnessAccount { .. }
        | Command::RemoveHarnessAccount { .. }
        | Command::SignInHarnessAccount { .. }
        | Command::CancelHarnessSignIn { .. }
        | Command::ProbeProvider { .. }
        | Command::FetchPlanUsage { .. }
        | Command::ProbeComputerPermissions { .. }
        | Command::TranscribeWav { .. }
        | Command::LoadUsageHistory { .. }
        | Command::LoadSkills { .. }
        | Command::SetSkillsEnabled { .. }
        | Command::TrashSkills { .. }
        | Command::LoadTaskState
        | Command::LoadUsageLedger { .. }
        | Command::ListInboxHistory { .. }
        | Command::LoadInboxNotifications { .. }
        | Command::LoadInbox
        | Command::ApplyGatewayInbox { .. }
        | Command::UpdateInboxItem { .. }
        | Command::SetNotificationPolicy { .. }
        | Command::LoadWorkspaceControl
        | Command::QueueTeamTask { .. }
        | Command::QueueTeamFollowUp { .. }
        | Command::PrepareTeamRun { .. }
        | Command::LoadCommandResourceUsage { .. }
        | Command::ListRemoteExecutions { .. }
        | Command::ListTeamRuns { .. }
        | Command::ListTeamDecisions { .. }
        | Command::ResolveTeamDecision { .. }
        | Command::GetTeamRun { .. }
        | Command::GetTeamAudit { .. }
        | Command::StopTeamRun { .. }
        | Command::GetTeamRecovery { .. }
        | Command::ConfirmTeamRecovery { .. }
        | Command::ResumeTeamAssignment { .. }
        | Command::PrepareTeamIntegration { .. }
        | Command::ApplyTeamIntegration { .. }
        | Command::ReconcileTeamIntegration { .. }
        | Command::SaveWorkspaceRecord { .. }
        | Command::RemoveWorkspaceRecord { .. }
        | Command::StartAutomation { .. }
        | Command::GetAutomationRun { .. }
        | Command::ListAutomationRuns { .. }
        | Command::GetWorkflowInsights { .. }
        | Command::ResolveAutomationGate { .. }
        | Command::StopAutomation { .. }
        | Command::SetRoutinePaused { .. }
        | Command::PreviewRoutineSchedule { .. }
        | Command::GenerateWorkflow { .. }
        | Command::PrepareProject { .. }
        | Command::ReadProjectOrigin { .. }
        | Command::ListProjectAssets { .. }
        | Command::ReadProjectAsset { .. }
        | Command::ListKits { .. }
        | Command::ListWorkflowFiles { .. }
        | Command::OpenWorkflow { .. }
        | Command::ExportWorkflow { .. }
        | Command::ImportWorkspaceArtifact { .. }
        | Command::ListArtifactRetention { .. }
        | Command::CleanupArtifact { .. }
        | Command::ListArtifactLibrary { .. }
        | Command::ReadWorkflowPdfPage { .. }
        | Command::RenderArtifactPdfPage { .. }
        | Command::ReadArtifactHtmlManifest { .. }
        | Command::ReadArtifactHtmlSource { .. }
        | Command::ReadWorkflowHtml { .. }
        | Command::ReadArtifactDocument { .. }
        | Command::ReadWorkspaceArtifact { .. }
        | Command::SaveTaskState { .. }
        | Command::RemoveSession
        | Command::RemoveProject { .. }
        | Command::HydrateSession { .. }
        | Command::SearchSessionMessages { .. }
        | Command::LoadTaskSummaries { .. }
        | Command::ListProviderSessions { .. }
        | Command::LoadProviderSession { .. }
        | Command::LoadComposerDrafts
        | Command::SaveComposerDrafts { .. }
        | Command::ApplyComposerDraftChanges { .. }
        | Command::StoreBlob { .. }
        | Command::ImportAttachment { .. }
        | Command::ImportPathAttachment { .. }
        | Command::ReadBlob { .. }
        | Command::ReadAttachment { .. }
        | Command::SweepBlobs
        | Command::ForkSessionFromResponse { .. }
        | Command::RewindSessionToMessage { .. }
        | Command::ForkProviderSession { .. }
        | Command::Workspace { .. }
        | Command::OpenTerminal { .. }
        | Command::WriteTerminal { .. }
        | Command::ResizeTerminal { .. }
        | Command::CloseTerminal
        | Command::CloseSession => {
            bail!("daemon received a command in the wrong dispatch path")
        }
    }
    Ok(ResponsePayload::Ack)
}

fn ensure_shell_environment() {
    static REFRESHED: OnceLock<()> = OnceLock::new();
    REFRESHED.get_or_init(|| {
        crate::command_env::refresh_from_default_shell();
    });
}

fn decode_enum<T: DeserializeOwned>(value: &str) -> anyhow::Result<T> {
    serde_json::from_value(Value::String(value.to_owned()))
        .with_context(|| format!("invalid protocol enum value {value:?}"))
}

pub fn encode_enum<T: Serialize>(value: T) -> anyhow::Result<String> {
    serde_json::to_value(value)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| anyhow!("protocol enum did not serialize as a string"))
}

pub(crate) fn event_to_wire(event: DriverEvent) -> anyhow::Result<WireDriverEvent> {
    let (kind, payload) = match event {
        DriverEvent::RuntimeEventCursorAdvanced(_) => {
            bail!("client-only runtime cursors cannot be sent by the daemon")
        }
        DriverEvent::Connected { provider_cursor } => {
            ("connected", serde_json::to_value(provider_cursor)?)
        }
        DriverEvent::AgentPresetSelected(preset) => {
            ("agentPresetSelected", serde_json::to_value(preset)?)
        }
        DriverEvent::AutoTitleUpdated(title) => ("autoTitleUpdated", serde_json::to_value(title)?),
        DriverEvent::AvailableCommands(commands) => {
            ("availableCommands", serde_json::to_value(commands)?)
        }
        DriverEvent::TurnStarted => ("turnStarted", Value::Null),
        DriverEvent::TurnParked => ("turnParked", Value::Null),
        DriverEvent::TextDelta(text) => ("textDelta", Value::String(text)),
        DriverEvent::ReasoningDelta(text) => ("reasoningDelta", Value::String(text)),
        DriverEvent::Activity {
            id,
            kind,
            title,
            detail,
            complete,
        } => (
            "activity",
            json!({
                "id": id,
                "kind": kind,
                "title": title,
                "detail": detail,
                "complete": complete,
            }),
        ),
        DriverEvent::RichActivity(activity) => ("richActivity", serde_json::to_value(activity)?),
        DriverEvent::BackgroundWork(work) => ("backgroundWork", serde_json::to_value(work)?),
        DriverEvent::Permission {
            request_id,
            title,
            detail,
            options,
        } => (
            "permission",
            json!({
                "requestId": request_id,
                "title": title,
                "detail": detail,
                "options": options,
            }),
        ),
        DriverEvent::UserInputRequested {
            request_id,
            questions,
        } => (
            "userInputRequested",
            json!({
                "requestId": request_id,
                "questions": questions,
            }),
        ),
        DriverEvent::ComputerUseUpdated(state) => (
            "computerUseUpdated",
            serde_json::to_value(ComputerUseWire {
                target: state.target,
                phase: state.phase,
                visible: state.visible,
                image_url: state.image_url,
            })?,
        ),
        DriverEvent::TeamFollowUpQueued { message } => {
            ("teamFollowUpQueued", json!({"message":message}))
        }
        DriverEvent::PromptSubmitted {
            message,
            turn_id,
            message_id,
        } => (
            "promptSubmitted",
            json!({ "message": message, "turnId": turn_id, "messageId": message_id }),
        ),
        DriverEvent::SteerAccepted { message } => ("steerAccepted", json!({ "message": message })),
        DriverEvent::SteerRejected { message, reason } => (
            "steerRejected",
            json!({ "message": message, "reason": reason }),
        ),
        DriverEvent::UsageUpdated {
            context_tokens,
            context_window,
        } => (
            "usageUpdated",
            json!({
                "contextTokens": context_tokens,
                "contextWindow": context_window,
            }),
        ),
        DriverEvent::PlanUsageUpdated(usage) => ("planUsageUpdated", serde_json::to_value(usage)?),
        DriverEvent::GoalUpdated(goal) => ("goalUpdated", serde_json::to_value(goal)?),
        DriverEvent::TurnFinished { success, summary } => (
            "turnFinished",
            json!({ "success": success, "summary": summary }),
        ),
        DriverEvent::Error(error) => ("error", Value::String(error)),
        DriverEvent::ProcessExited => ("processExited", Value::Null),
    };
    Ok(WireDriverEvent::new(kind, payload))
}

pub fn event_from_wire(event: WireDriverEvent) -> anyhow::Result<DriverEvent> {
    let payload = event.payload;
    Ok(match event.kind.as_str() {
        "connected" => DriverEvent::Connected {
            provider_cursor: serde_json::from_value(payload)?,
        },
        "agentPresetSelected" => DriverEvent::AgentPresetSelected(serde_json::from_value(payload)?),
        "autoTitleUpdated" => DriverEvent::AutoTitleUpdated(serde_json::from_value(payload)?),
        "availableCommands" => DriverEvent::AvailableCommands(serde_json::from_value(payload)?),
        "turnStarted" => DriverEvent::TurnStarted,
        "turnParked" => DriverEvent::TurnParked,
        "textDelta" => DriverEvent::TextDelta(serde_json::from_value(payload)?),
        "reasoningDelta" => DriverEvent::ReasoningDelta(serde_json::from_value(payload)?),
        "activity" => {
            let activity: ActivityWire = serde_json::from_value(payload)?;
            DriverEvent::Activity {
                id: activity.id,
                kind: activity.kind,
                title: activity.title,
                detail: activity.detail,
                complete: activity.complete,
            }
        }
        "richActivity" => DriverEvent::RichActivity(serde_json::from_value(payload)?),
        "backgroundWork" => DriverEvent::BackgroundWork(serde_json::from_value(payload)?),
        "permission" => {
            let permission: PermissionWire = serde_json::from_value(payload)?;
            DriverEvent::Permission {
                request_id: permission.request_id,
                title: permission.title,
                detail: permission.detail,
                options: permission.options,
            }
        }
        "userInputRequested" => {
            let request: UserInputWire = serde_json::from_value(payload)?;
            DriverEvent::UserInputRequested {
                request_id: request.request_id,
                questions: request.questions,
            }
        }
        "computerUseUpdated" => {
            let state: ComputerUseWire = serde_json::from_value(payload)?;
            DriverEvent::ComputerUseUpdated(ComputerUseState {
                target: state.target,
                phase: state.phase,
                visible: state.visible,
                image_url: state.image_url,
            })
        }
        "teamFollowUpQueued" => DriverEvent::TeamFollowUpQueued {
            message: serde_json::from_value(payload["message"].clone())?,
        },
        "promptSubmitted" => {
            let submitted: SubmittedPromptWire = serde_json::from_value(payload)?;
            DriverEvent::PromptSubmitted {
                message: submitted.message,
                turn_id: submitted.turn_id,
                message_id: submitted.message_id,
            }
        }
        "steerAccepted" => {
            let steer: AcceptedSteerWire = serde_json::from_value(payload)?;
            DriverEvent::SteerAccepted {
                message: steer.message,
            }
        }
        "steerRejected" => {
            let steer: RejectedSteerWire = serde_json::from_value(payload)?;
            DriverEvent::SteerRejected {
                message: steer.message,
                reason: steer.reason,
            }
        }
        "usageUpdated" => {
            let usage: UsageWire = serde_json::from_value(payload)?;
            DriverEvent::UsageUpdated {
                context_tokens: usage.context_tokens,
                context_window: usage.context_window,
            }
        }
        "planUsageUpdated" => DriverEvent::PlanUsageUpdated(serde_json::from_value(payload)?),
        "goalUpdated" => DriverEvent::GoalUpdated(serde_json::from_value(payload)?),
        "turnFinished" => {
            let finished: TurnFinishedWire = serde_json::from_value(payload)?;
            DriverEvent::TurnFinished {
                success: finished.success,
                summary: finished.summary,
            }
        }
        "error" => DriverEvent::Error(serde_json::from_value(payload)?),
        "processExited" => DriverEvent::ProcessExited,
        kind => bail!("daemon sent an unsupported driver event {kind:?}"),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubmittedPromptWire {
    message: String,
    turn_id: Uuid,
    message_id: Uuid,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivityWire {
    id: Option<String>,
    kind: ActivityKind,
    title: String,
    detail: Option<String>,
    complete: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PermissionWire {
    request_id: String,
    title: String,
    detail: String,
    options: Vec<PermissionOption>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserInputWire {
    request_id: String,
    questions: Vec<crate::model::UserInputQuestion>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ComputerUseWire {
    target: Option<ComputerTarget>,
    phase: ComputerUsePhase,
    visible: bool,
    image_url: Option<String>,
}

#[derive(Deserialize)]
struct AcceptedSteerWire {
    message: String,
}

#[derive(Deserialize)]
struct RejectedSteerWire {
    message: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageWire {
    context_tokens: Option<u64>,
    context_window: Option<u64>,
}

#[derive(Deserialize)]
struct TurnFinishedWire {
    success: bool,
    summary: Option<String>,
}

/// Pickers offer aliases such as `sonnet`; a team run needs the exact model so
/// that its limits are known and it cannot change model between attempts.
fn pin_agent_model(
    mut record: waku_protocol::control::ControlRecord,
) -> waku_protocol::control::ControlRecord {
    if let waku_protocol::control::ControlRecord::Agent(agent) = &mut record
        && let Some(model) = agent.model.as_deref().map(str::trim)
        && !model.is_empty()
    {
        agent.model = Some(crate::model_catalog::exact_model_id(agent.provider, model));
    }
    record
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_runtime_projection_keeps_newer_transcript_cursor() {
        let runtime_id = Uuid::new_v4();
        let epoch = Uuid::new_v4();
        let mut existing = AgentSession::new(Uuid::new_v4(), ProviderKind::Codex);
        existing.status = SessionStatus::Working;
        existing.runtime_event_cursor = Some(crate::model::RuntimeEventCursor {
            runtime_id,
            epoch,
            sequence: 10,
        });
        existing.push_message(crate::model::MessageRole::Assistant, "complete so far");

        let mut stale = existing.clone();
        stale.title = "Renamed elsewhere".into();
        stale.messages.clear();
        stale.runtime_event_cursor = Some(crate::model::RuntimeEventCursor {
            runtime_id,
            epoch,
            sequence: 7,
        });

        assert!(session_projection_precedes(
            &existing,
            &stale,
            Some(runtime_id)
        ));
        merge_stale_session_metadata(&mut existing, stale);
        assert_eq!(existing.title, "Renamed elsewhere");
        assert_eq!(existing.messages.len(), 1);
        assert_eq!(existing.runtime_event_cursor.unwrap().sequence, 10);
    }

    #[test]
    fn client_projection_cannot_replace_a_daemon_checkpoint() {
        let mut existing = AgentSession::new(Uuid::new_v4(), ProviderKind::Codex);
        existing.begin_turn("change it");
        existing.finish_active_turn(crate::model::TurnStatus::Completed);
        let checkpoint = Checkpoint {
            turn_count: 1,
            git_ref: "refs/waku/canonical".into(),
            status: CheckpointStatus::Ready,
            files: Vec::new(),
            additions: 0,
            deletions: 0,
            created_at: 1,
        };
        existing.turns[0].checkpoint = Some(checkpoint.clone());

        let mut incoming = existing.clone();
        incoming.turns[0].checkpoint = Some(Checkpoint {
            git_ref: "refs/waku/stale-client".into(),
            ..checkpoint.clone()
        });
        preserve_daemon_checkpoints(&existing, &mut incoming);

        assert_eq!(incoming.turns[0].checkpoint.as_ref(), Some(&checkpoint));
    }

    #[test]
    fn response_fork_titles_follow_one_numbered_sequence() {
        assert_eq!(
            next_response_fork_title("Fix the bug", ["Fix the bug"]),
            "Fix the bug (2)"
        );
        assert_eq!(
            next_response_fork_title(
                "Fix the bug (2)",
                ["Fix the bug", "Fix the bug (2)", "Fix the bug (4)"]
            ),
            "Fix the bug (5)"
        );
        assert_eq!(
            next_response_fork_title("Plan (2026)", ["Plan (2026)"]),
            "Plan (2026) (2)"
        );
    }

    #[test]
    fn message_rewind_requires_a_settled_user_turn_and_provider_cursor() {
        let mut session = AgentSession::new(Uuid::new_v4(), ProviderKind::Codex);
        session.begin_turn("change it");
        session.mark_active_turn_provider_started();
        session.provider_cursor = Some(ProviderResumeCursor::Codex {
            thread_id: "thread".into(),
        });
        session.finish_active_turn(crate::model::TurnStatus::Completed);

        assert!(validate_message_rewind(&session, 1).is_ok());

        let mut busy = session.clone();
        busy.status = SessionStatus::Working;
        assert!(validate_message_rewind(&busy, 1).is_err());

        let mut missing_cursor = session.clone();
        missing_cursor.provider_cursor = None;
        assert!(validate_message_rewind(&missing_cursor, 1).is_err());

        let mut missing_message = session;
        missing_message.messages.clear();
        assert!(validate_message_rewind(&missing_message, 1).is_err());
    }

    #[test]
    fn team_followup_both_wire_codecs_agree_on_message_identity() {
        let message = crate::model::QueuedMessage::new("API evidence");
        let wire = event_to_wire(DriverEvent::TeamFollowUpQueued {
            message: message.clone(),
        })
        .unwrap();
        let shared = waku_protocol::event_to_wire(DriverEvent::TeamFollowUpQueued {
            message: message.clone(),
        })
        .unwrap();
        assert_eq!(wire.kind, shared.kind);
        assert_eq!(wire.payload, shared.payload);
        for event in [
            event_from_wire(shared).unwrap(),
            waku_protocol::event_from_wire(wire).unwrap(),
        ] {
            let DriverEvent::TeamFollowUpQueued { message: decoded } = event else {
                panic!("event")
            };
            assert_eq!(decoded.id, message.id);
            assert_eq!(decoded.content, message.content);
        }
    }

    #[test]
    fn wire_event_round_trip_preserves_ordered_delta_payload() {
        let wire = event_to_wire(DriverEvent::TextDelta("hello".into())).unwrap();
        assert_eq!(wire.kind, "textDelta");
        assert!(matches!(
            event_from_wire(wire).unwrap(),
            DriverEvent::TextDelta(text) if text == "hello"
        ));
    }

    #[test]
    fn wire_event_round_trip_preserves_prompt_submission_identity() {
        let turn_id = Uuid::new_v4();
        let message_id = Uuid::new_v4();
        let wire = event_to_wire(DriverEvent::PromptSubmitted {
            message: "ship it".into(),
            turn_id,
            message_id,
        })
        .unwrap();
        assert_eq!(wire.kind, "promptSubmitted");
        assert_eq!(wire.payload["message"], "ship it");
        assert_eq!(wire.payload["turnId"], turn_id.to_string());
        assert_eq!(wire.payload["messageId"], message_id.to_string());
        assert!(matches!(
            event_from_wire(wire).unwrap(),
            DriverEvent::PromptSubmitted { message, turn_id: decoded_turn, message_id: decoded_message }
                if message == "ship it" && decoded_turn == turn_id && decoded_message == message_id
        ));
    }
}

/// Provider connections conservatively keep their source documents protected,
/// including the gap before the client saves its next task projection.
fn artifact_protection(
    state: &PersistedState,
    sessions: &HashMap<Uuid, (Uuid, driver::DriverHandle)>,
) -> (
    std::collections::HashSet<Uuid>,
    std::collections::HashSet<Uuid>,
) {
    let mut tasks: std::collections::HashSet<_> = sessions.keys().copied().collect();
    let mut projects = std::collections::HashSet::new();
    for task in &state.sessions {
        if tasks.contains(&task.id) || task.is_busy() || !task.queued_messages.is_empty() {
            tasks.insert(task.id);
            projects.insert(task.project_id);
        }
    }
    (tasks, projects)
}

#[cfg(test)]
mod artifact_cleanup_tests {
    use super::*;
    struct LiveProvider;
    impl driver::DriverControl for LiveProvider {
        fn prompt(&self, _: String) {}
        fn cancel(&self) {}
        fn respond(&self, _: String, _: String) {}
        fn rollback(&self, _: usize) -> anyhow::Result<Option<ProviderResumeCursor>> {
            Ok(None)
        }
    }
    #[test]
    fn artifact_cleanup_protects_connected_provider_despite_idle_saved_projection() {
        let mut state = PersistedState::empty();
        let task = AgentSession::new(Uuid::new_v4(), ProviderKind::Codex);
        let mut sessions = HashMap::new();
        sessions.insert(
            task.id,
            (
                Uuid::new_v4(),
                DriverHandle::from_control(Arc::new(LiveProvider)),
            ),
        );
        state.sessions.push(task.clone());
        let (tasks, projects) = artifact_protection(&state, &sessions);
        assert!(tasks.contains(&task.id) && projects.contains(&task.project_id));
        sessions.clear();
        let (tasks, projects) = artifact_protection(&state, &sessions);
        assert!(!tasks.contains(&task.id) && !projects.contains(&task.project_id));
        state.sessions[0].status = SessionStatus::Background;
        let (tasks, projects) = artifact_protection(&state, &sessions);
        assert!(tasks.contains(&task.id) && projects.contains(&task.project_id));
    }
}
