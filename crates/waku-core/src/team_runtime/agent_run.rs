//! One saved agent working in one ordinary conversation: start or resume its
//! harness, send a message, and return its closing answer. Workflow stages and
//! board tasks both run here, so both show up, stop and count the same way.
use super::*;

/// Where an agent works. A folder without Git has no branch of its own.
#[derive(Clone, Debug)]
pub(super) struct WorkFolder {
    pub path: PathBuf,
    pub branch: Option<String>,
}
pub(super) struct AgentRun<'a> {
    /// The conversation, new or already saved.
    pub thread: Uuid,
    /// Names this run's stream of events.
    pub runtime_id: Uuid,
    pub project_id: Uuid,
    pub title: String,
    pub agent: &'a AgentProfile,
    pub prompt: String,
    pub folder: &'a WorkFolder,
    /// Carry the saved conversation on instead of replacing it.
    pub resume: bool,
    /// It only looks; whatever it changes elsewhere is not brought back.
    pub reading: bool,
}

/// The access a saved agent has, as the closest mode its own harness offers.
fn runtime_mode(access: &waku_protocol::teams::AgentAccess) -> RuntimeMode {
    match (access.workspace_write, access.shell, access.network) {
        (true, true, true) => RuntimeMode::FullAccess,
        (true, true, false) => RuntimeMode::Auto,
        (true, false, _) => RuntimeMode::AutoAcceptEdits,
        // Anything beyond reading asks the user in the task.
        (false, _, _) => RuntimeMode::Ask,
    }
}

impl TeamRuntime {
    pub(super) fn run_agent_in_thread(
        &self,
        run: AgentRun<'_>,
        cancelled: &AtomicBool,
    ) -> Result<String> {
        let AgentRun {
            thread,
            runtime_id,
            project_id,
            title,
            agent,
            prompt,
            folder,
            resume,
            reading,
        } = run;
        let computer = agent.execution.computer;
        let settings = self.settings.get();
        ensure!(
            computer.is_some() || !settings.disabled_providers.contains(&agent.provider),
            "{} is turned off in Settings",
            agent.provider.display_name()
        );
        ensure!(
            !self.harness_sessions.lock().contains_key(&thread),
            "This conversation is already running. Stop it or let it finish first"
        );
        if let Some(scope) = self
            .control
            .stopping_budget(agent.id, project_id, unix_time())?
        {
            bail!(
                "The monthly budget for this {} is used up. Raise it or allow more work first",
                match scope {
                    waku_protocol::board::BudgetScope::Agent => "agent",
                    waku_protocol::board::BudgetScope::Project => "project",
                }
            );
        }
        // Another computer uses its own sign-in.
        let account_home = match computer {
            Some(_) => None,
            None => crate::accounts::home(&settings, agent.provider, agent.account_id)?,
        };
        let mode = runtime_mode(&agent.access);
        let (mut projection, cursor) = {
            let mut state = self.state.lock();
            if resume {
                let saved = state
                    .session_mut(thread)
                    .context("The conversation was removed")?;
                self.store.hydrate(saved)?;
                ensure!(!saved.is_busy(), "This conversation is still working");
            } else {
                let mut session = AgentSession::new(project_id, agent.provider);
                session.id = thread;
                session.title = title.chars().take(160).collect();
                session.account_id = agent.account_id;
                session.workspace = match &folder.branch {
                    Some(branch) => SessionWorkspace::Worktree {
                        path: folder.path.clone(),
                        branch: branch.clone(),
                    },
                    None => SessionWorkspace::Local,
                };
                state.sessions.retain(|existing| existing.id != thread);
                state.push_session(session);
            }
            let session = state.session_mut(thread).context("Task was not created")?;
            session.model = agent.model.clone();
            session.runtime_mode = mode;
            session.begin_turn(prompt.clone());
            session.status = SessionStatus::Connecting;
            let projection = projection::Projection::new(session);
            let cursor = session.provider_cursor.clone();
            self.store.save(&mut state)?;
            (projection, cursor)
        };
        self.publisher().tasks_changed();
        // Counted from here, so a harness that fails to start still shows as a run.
        let counted = Uuid::new_v4();
        self.control
            .begin_agent_run(counted, agent.id, project_id, thread, unix_time())?;
        let sink = self.publisher().begin(thread, runtime_id);
        let (wake, _wakes) = smol::channel::bounded(1);
        let (events, receiver) = driver::event_channel(wake);
        let started = match computer {
            Some(computer) => self.start_elsewhere(
                elsewhere::Leaving {
                    computer,
                    errand: waku_protocol::errand::Errand {
                        id: thread,
                        runtime_id,
                        project_id,
                        project_name: self.project_name(project_id),
                        commit: String::new(),
                        folder: String::new(),
                        agent: agent.clone(),
                        title,
                        prompt: prompt.clone(),
                    },
                    folder: &folder.path,
                    reading,
                },
                cancelled,
                events,
            ),
            None => self.executor.start_harness(
                agent.provider,
                driver::DriverStartOptions {
                    binary: PathBuf::new(),
                    account_home,
                    cwd: folder.path.clone(),
                    mode,
                    model: agent.model.clone(),
                    reasoning_effort: None,
                    service_tier: None,
                    context_window: None,
                    agent_preset: None,
                    computer_use_enabled: false,
                    provider_cursor: cursor,
                },
                driver::WorkspaceContext {
                    task_id: thread,
                    project_id,
                    control_path: self.control.path(),
                    settings_path: self.settings.path(),
                    mode,
                    usage_only: true,
                },
                events,
            ),
        };
        let handle = match started {
            Ok(handle) => handle,
            Err(error) => {
                self.end_agent(thread, runtime_id, &sink, &mut projection, Some(&error));
                self.count_run_end(counted);
                return Err(error);
            }
        };
        self.harness_sessions
            .lock()
            .insert(thread, (runtime_id, handle.clone()));
        handle.prompt(prompt);

        let mut stopping = None;
        let mut last_error = None;
        let mut persisted = Instant::now();
        let mut dirty = false;
        let finished = loop {
            if cancelled.load(Ordering::Acquire) {
                let since = *stopping.get_or_insert_with(|| {
                    handle.cancel();
                    Instant::now()
                });
                // What it did elsewhere so far still has to travel here.
                let patience = if computer.is_some() { 45 } else { 10 };
                if since.elapsed() >= Duration::from_secs(patience) {
                    break Ok(None);
                }
            }
            match receiver.recv_timeout(Duration::from_millis(120)) {
                Ok(event) => {
                    let end = match &event {
                        DriverEvent::TurnFinished { success, summary } => {
                            // The turn's own reason beats earlier notices, such
                            // as a connected server that did not start.
                            if let (false, Some(reason)) = (*success, summary) {
                                last_error = Some(reason.clone());
                            }
                            Some(*success)
                        }
                        DriverEvent::ProcessExited => Some(false),
                        DriverEvent::Error(reason) => {
                            last_error = Some(reason.clone());
                            None
                        }
                        _ => None,
                    };
                    if let Err(error) = self.record(thread, &sink, &mut projection, event) {
                        break Err(error);
                    }
                    dirty = true;
                    if end.is_some() {
                        break Ok(end);
                    }
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break Ok(None),
            }
            if dirty && persisted.elapsed() >= Duration::from_millis(250) {
                if let Err(error) = self.store.save(&mut self.state.lock()) {
                    break Err(error.into());
                }
                persisted = Instant::now();
                dirty = false;
            }
        };
        self.harness_sessions
            .lock()
            .retain(|task, (runtime, _)| *task != thread || *runtime != runtime_id);
        drop(handle);
        // While this computer stops, the way to collect the work is kept.
        if computer.is_some() && !self.stopping.load(Ordering::Acquire) {
            self.control.forget_errand(thread);
        }
        self.count_run_end(counted);
        let failure = match finished {
            Ok(Some(true)) => None,
            Ok(_) if cancelled.load(Ordering::Acquire) => {
                Some(anyhow::anyhow!("The agent was stopped"))
            }
            Ok(_) => Some(anyhow::anyhow!(last_error.unwrap_or_else(|| {
                "The agent stopped before finishing".to_owned()
            }))),
            Err(error) => Some(error),
        };
        let answer = self.end_agent(thread, runtime_id, &sink, &mut projection, failure.as_ref());
        failure.map_or(Ok(answer), Err)
    }

    fn start_elsewhere(
        &self,
        leaving: elsewhere::Leaving<'_>,
        cancelled: &AtomicBool,
        events: DriverEventSender,
    ) -> Result<driver::DriverHandle> {
        let thread = leaving.errand.id;
        let (handle, away) = self.elsewhere.start(leaving, cancelled, events)?;
        self.control.keep_errand(thread, &away)?;
        Ok(handle)
    }
    fn project_name(&self, id: Uuid) -> String {
        self.state
            .lock()
            .projects
            .iter()
            .find(|project| project.id == id)
            .map_or_else(|| "Project".into(), |project| project.name.clone())
    }

    fn count_run_end(&self, run: Uuid) {
        if let Err(error) = self.control.end_agent_run(run, unix_time()) {
            eprintln!("Agent run record: {error:#}");
        }
    }

    fn record(
        &self,
        task: Uuid,
        sink: &crate::server::EventSink,
        projection: &mut projection::Projection,
        event: DriverEvent,
    ) -> Result<()> {
        let mut state = self.state.lock();
        let session = state.session_mut(task).context("Task was removed")?;
        projection.apply(session, &event);
        // This is an ordinary task, not a Teams assignment.
        session.team_assignment_status = None;
        if matches!(
            event,
            DriverEvent::Permission { .. } | DriverEvent::UserInputRequested { .. }
        ) {
            session.status = SessionStatus::Waiting;
        }
        let boundary = matches!(
            event,
            DriverEvent::TurnStarted
                | DriverEvent::TurnFinished { .. }
                | DriverEvent::Permission { .. }
                | DriverEvent::UserInputRequested { .. }
        );
        session.runtime_event_cursor = Some(sink.record(crate::daemon::event_to_wire(event)?)?);
        drop(state);
        if boundary {
            self.publisher().tasks_changed();
        }
        Ok(())
    }

    /// Settle the task for every client and return the agent's final answer.
    fn end_agent(
        &self,
        task: Uuid,
        runtime_id: Uuid,
        sink: &crate::server::EventSink,
        projection: &mut projection::Projection,
        failure: Option<&anyhow::Error>,
    ) -> String {
        let open = self
            .state
            .lock()
            .sessions
            .iter()
            .find(|session| session.id == task)
            .is_some_and(|session| session.active_turn_id().is_some());
        if open && let Some(error) = failure {
            for event in [
                DriverEvent::Error(bounded_reason(error)),
                DriverEvent::TurnFinished {
                    success: false,
                    summary: None,
                },
            ] {
                if let Err(error) = self.record(task, sink, projection, event) {
                    eprintln!("Workflow task projection: {error:#}");
                }
            }
        }
        let mut state = self.state.lock();
        let answer = state
            .sessions
            .iter()
            .find(|session| session.id == task)
            .and_then(|session| {
                session
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == MessageRole::Assistant && !m.content.trim().is_empty())
            })
            .map(|message| message.content.clone())
            .unwrap_or_default();
        if let Err(error) = self.store.save(&mut state) {
            eprintln!("Workflow task persistence: {error}");
        }
        drop(state);
        self.publisher().finish(task, runtime_id);
        self.publisher().tasks_changed();
        answer
    }
}
