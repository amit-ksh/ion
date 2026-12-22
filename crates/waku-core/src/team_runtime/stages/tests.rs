use super::*;
use crate::{control::ControlStore, driver::DriverControl};
use waku_protocol::control::*;

/// A harness that writes one line per turn, and reviews what it finds.
struct ScriptedHarness {
    directory: PathBuf,
    events: DriverEventSender,
    turns: Arc<Mutex<Vec<String>>>,
    crash: bool,
}
impl DriverControl for ScriptedHarness {
    fn prompt(&self, prompt: String) {
        self.turns.lock().push(prompt.clone());
        let builds = self
            .turns
            .lock()
            .iter()
            .filter(|p| p.contains("Your step (1"))
            .count();
        self.events.send(DriverEvent::TurnStarted).unwrap();
        if self.crash {
            self.events
                .send(DriverEvent::Error("Not signed in".into()))
                .unwrap();
            self.events
                .send(DriverEvent::TurnFinished {
                    success: false,
                    summary: Some("Your plan does not include this model".into()),
                })
                .unwrap();
            return;
        }
        let answer = if prompt.contains("Your step (1") {
            // Wrong first, then correct code that a reviewer still rejects once.
            let text = ["broken", "works", "works well"][builds.min(3) - 1];
            std::fs::write(self.directory.join("out.txt"), text).unwrap();
            format!("Wrote {text}")
        } else if std::fs::read_to_string(self.directory.join("out.txt")).unwrap() == "works well" {
            "Meets the goal.\n**VERDICT: PASS**".to_owned()
        } else {
            "out.txt: say how well it works.\nVERDICT: FAIL".to_owned()
        };
        self.events.send(DriverEvent::TextDelta(answer)).unwrap();
        self.events
            .send(DriverEvent::TurnFinished {
                success: true,
                summary: None,
            })
            .unwrap();
    }
    fn cancel(&self) {}
    fn respond(&self, _: String, _: String) {}
    fn rollback(&self, _: usize) -> Result<Option<ProviderResumeCursor>> {
        Ok(None)
    }
}
struct Harnesses {
    directory: PathBuf,
    turns: Arc<Mutex<Vec<String>>>,
    modes: Mutex<Vec<RuntimeMode>>,
    crash: bool,
}
impl Executor for Harnesses {
    fn ready(&self, _: &AgentProfile) -> Result<DispatchHost> {
        Ok(DispatchHost::Local)
    }
    fn run(
        &self,
        _: &TeamCoordinator,
        _: NativeTeamStart,
        _: &Path,
        _: &DriverEventSender,
        _: &AtomicBool,
    ) -> Result<NativeTeamExit> {
        bail!("No team stage in this workflow")
    }
    fn start_harness(
        &self,
        _: ProviderKind,
        options: driver::DriverStartOptions,
        _: driver::WorkspaceContext,
        events: DriverEventSender,
    ) -> Result<driver::DriverHandle> {
        self.modes.lock().push(options.mode);
        Ok(driver::DriverHandle::from_control(Arc::new(
            ScriptedHarness {
                directory: options.cwd,
                events,
                turns: self.turns.clone(),
                crash: self.crash,
            },
        )))
    }
    fn create_worktree(
        &self,
        _: &Path,
        _: Uuid,
        _: Uuid,
        _: &str,
        _: Option<&str>,
    ) -> Result<waku_protocol::git::CreatedWorktree> {
        Ok(waku_protocol::git::CreatedWorktree {
            path: self.directory.join("worktree"),
            branch: "waku/loop".into(),
        })
    }
}
struct Fixture {
    directory: PathBuf,
    runtime: Arc<TeamRuntime>,
    harnesses: Arc<Harnesses>,
    run: Uuid,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.runtime.shutdown();
        let jobs: Vec<_> = self.runtime.stage_jobs.lock().drain().collect();
        for (_, job) in jobs {
            let _ = job.thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
/// Passes once the file says it works; `git grep` behaves alike everywhere.
fn check_command() -> StageCommand {
    StageCommand {
        argv: ["git", "grep", "--no-index", "-n", "works", "--", "out.txt"]
            .map(str::to_owned)
            .to_vec(),
        timeout_seconds: 60,
    }
}
impl Fixture {
    fn new(review_rounds: u8, crash: bool) -> Self {
        let directory = std::env::temp_dir().join(format!("ion-stage-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(directory.join("worktree")).unwrap();
        let path = directory.join("control.db");
        let control = ControlStore::new(path.clone());
        let agent = Uuid::new_v4();
        let project = Uuid::new_v4();
        control
            .save(
                0,
                ControlRecord::Agent(AgentProfile {
                    account_id: None,
                    id: agent,
                    name: "Builder".into(),
                    expertise: String::new(),
                    instructions: "Work carefully".into(),
                    provider: ProviderKind::Claude,
                    model: None,
                    expected_output: String::new(),
                    execution: Default::default(),
                    access: AgentAccess {
                        workspace_write: true,
                        shell: true,
                        ..Default::default()
                    },
                    max_parallel_tasks: 1,
                }),
            )
            .unwrap();
        let back = |pass| WorkflowTransition::OnResult {
            on_pass: pass,
            on_fail: WorkflowTarget::Stage { index: 0 },
        };
        let workflow = Workflow {
            id: Uuid::new_v4(),
            name: "Feature".into(),
            project_id: project,
            prompt: "Make it work".into(),
            limits: None,
            stages: vec![
                WorkflowStage {
                    title: "Build".into(),
                    instructions: "Build the change".into(),
                    action: StageAction::Agent { agent_id: agent },
                    ..Default::default()
                },
                WorkflowStage {
                    title: "Check".into(),
                    action: StageAction::Check {
                        commands: vec![check_command()],
                    },
                    max_rounds: Some(3),
                    transition: back(WorkflowTarget::Stage { index: 2 }),
                    ..Default::default()
                },
                WorkflowStage {
                    title: "Review".into(),
                    instructions: "Review the change".into(),
                    action: StageAction::Agent { agent_id: agent },
                    max_rounds: Some(review_rounds),
                    transition: back(WorkflowTarget::Finish),
                    ..Default::default()
                },
            ],
        };
        let definition = workflow.id;
        let revision = control
            .save(
                control.load().unwrap().revision,
                ControlRecord::Workflow(workflow),
            )
            .unwrap()
            .revision;
        let coordinator = Arc::new(TeamCoordinator::new(path));
        let run = Uuid::new_v4();
        coordinator
            .start_automation(run, definition, revision, unix_time())
            .unwrap();
        let store = Arc::new(StateStore::new(directory.join("tasks.db")));
        let mut state = store.load().unwrap();
        state.projects.push(Project {
            id: project,
            name: "Project".into(),
            path: directory.join("project"),
            created_at: unix_time(),
        });
        store.save(&mut state).unwrap();
        let harnesses = Arc::new(Harnesses {
            directory: directory.clone(),
            turns: Default::default(),
            modes: Default::default(),
            crash,
        });
        let runtime = TeamRuntime::with_executor(
            coordinator,
            store,
            Arc::new(Mutex::new(state)),
            Arc::new(DaemonSettingsStore::open(directory.join("settings.json")).unwrap()),
            Default::default(),
            harnesses.clone(),
        );
        *runtime.publisher.lock() = Some(RuntimePublisher::for_test());
        Self {
            directory,
            runtime,
            harnesses,
            run,
        }
    }
    fn until(&self, done: impl Fn(&AutomationRun) -> bool) -> AutomationRun {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut after = None;
        loop {
            self.runtime.tick(&mut after).unwrap();
            let run = self.runtime.coordinator.automation_run(self.run).unwrap();
            if done(&run) {
                return run;
            }
            assert!(Instant::now() < deadline, "Workflow stalled: {run:#?}");
            thread::sleep(Duration::from_millis(50));
        }
    }
    fn answer(&self, run: &AutomationRun, approve: bool) -> AutomationRun {
        self.runtime
            .coordinator
            .resolve_automation_gate(
                run.id,
                run.revision,
                run.current_stage,
                approve,
                unix_time(),
            )
            .unwrap()
    }
}
fn waiting(run: &AutomationRun) -> bool {
    run.status == AutomationStatus::WaitingDecision
}

#[test]
fn a_loop_repeats_until_real_checks_and_the_reviewer_pass() {
    let f = Fixture::new(3, false);
    // Nothing runs on this computer before the exact command is allowed.
    let run = f.until(waiting);
    assert_eq!(run.stages[1].gate, Some(StageGate::Commands));
    assert!(run.reason.as_ref().unwrap().contains("git grep"));
    f.answer(&run, true);

    let run = f.until(|run| run.status == AutomationStatus::Completed);
    // Round one fails the check, round two the review, round three passes.
    assert_eq!(run.rounds.len(), 2);
    assert_eq!(run.rounds[0].stages.len(), 2);
    assert!(!run.rounds[0].stages[1].outcome.as_ref().unwrap().passed);
    assert_eq!(run.rounds[1].stages.len(), 3);
    assert!(run.rounds[1].stages[1].outcome.as_ref().unwrap().passed);
    assert_eq!(run.stages[2].rounds, 1);
    assert!(run.stages.iter().all(|s| s.completed));
    let turns = f.harnesses.turns.lock().clone();
    assert_eq!(turns.len(), 5);
    // Each failure reaches the next attempt as evidence.
    assert!(turns[1].contains("failed") && turns[1].contains("git grep"));
    assert!(turns[3].contains("say how well it works"));
    assert_eq!(f.harnesses.modes.lock()[0], RuntimeMode::Auto);

    // Every attempt is an ordinary task the user can open and continue.
    let state = f.runtime.state.lock();
    let tasks: Vec<_> = state
        .sessions
        .iter()
        .filter(|s| s.title.starts_with("Feature"))
        .collect();
    assert_eq!(tasks.len(), 5);
    assert!(tasks.iter().all(|s| s.status == SessionStatus::Idle
        && s.team_assignment_status.is_none()
        && s.workspace.path() == Some(f.directory.join("worktree").as_path())));
    drop(state);
    assert!(f.runtime.harness_sessions.lock().is_empty());
}

#[test]
fn the_round_limit_asks_and_approval_allows_exactly_one_more() {
    let f = Fixture::new(1, false);
    let run = f.until(waiting);
    f.answer(&run, true);
    // The scripted reviewer needs two rounds; lower the limit it has left.
    let run = f.until(|run| run.status == AutomationStatus::Completed || waiting(run));
    assert_eq!(run.status, AutomationStatus::Completed);

    let mut run = run;
    run.status = AutomationStatus::Running;
    run.stages[2].completed = false;
    run.current_stage = 2;
    let back = AutomationRoute {
        target: WorkflowTarget::Stage { index: 0 },
        artifact_id: None,
        sha256: None,
        matched: Some(false),
    };
    use crate::teams::stages::follow_for_test as follow;
    assert!(!follow(&mut run, back.clone()));
    assert_eq!(run.stages[2].gate, Some(StageGate::AnotherRound));
    assert_eq!(run.status, AutomationStatus::WaitingDecision);
    let rounds = run.rounds.len();
    run.stages[2].max_rounds = Some(2);
    assert!(follow(&mut run, back));
    assert_eq!((run.current_stage, run.rounds.len()), (0, rounds + 1));
}

#[test]
fn a_crashed_agent_asks_instead_of_counting_as_a_failed_review() {
    let f = Fixture::new(3, true);
    let run = f.until(waiting);
    assert_eq!(run.current_stage, 0);
    assert_eq!(run.stages[0].gate, Some(StageGate::RunAgain));
    // The notice came first; the reason the turn ended is what to act on.
    let reason = run.reason.as_ref().unwrap();
    assert!(
        reason.contains("Your plan does not include this model"),
        "{reason}"
    );
    assert!(run.rounds.is_empty());
    let first = run.stages[0].task_id;
    f.answer(&run, true);
    let run = f.until(|run| waiting(run) && run.stages[0].task_id != first);
    let stopped = f.answer(&run, false);
    assert_eq!(stopped.status, AutomationStatus::Canceled);
    f.runtime.tick(&mut None).unwrap();
    assert_eq!(f.harnesses.turns.lock().len(), 2);
}

#[test]
fn a_used_up_budget_stops_the_loop_and_asks() {
    let f = Fixture::new(3, false);
    let control = &f.runtime.control;
    let agent = control.load().unwrap().records[0].id();
    let budget = waku_protocol::board::WorkBudget {
        runs: Some(1),
        ..Default::default()
    };
    control
        .save_work_budget(waku_protocol::board::BudgetScope::Agent, agent, &budget)
        .unwrap();
    // The first round uses the only run; the check then sends the work back.
    let run = f.until(waiting);
    f.answer(&run, true);
    let run = f.until(|run| waiting(run) && run.stages[0].gate == Some(StageGate::RunAgain));
    assert!(run.reason.unwrap().contains("budget"));
    assert_eq!(f.harnesses.turns.lock().len(), 1);
}

#[test]
fn a_restart_never_repeats_an_agent_that_may_have_changed_files() {
    let f = Fixture::new(3, false);
    let coordinator = &f.runtime.coordinator;
    coordinator
        .tick_automations(
            &f.runtime
                .state
                .lock()
                .projects
                .iter()
                .map(|p| p.id)
                .collect(),
            unix_time(),
        )
        .unwrap();
    let stage = coordinator.owned_stages().unwrap().remove(0);
    let worktree = AutomationWorktree {
        path: f.directory.join("worktree"),
        branch: "waku/loop".into(),
    };
    assert!(coordinator.launch_stage(&stage, &worktree).unwrap());
    // No worker holds this stage, as after a restart.
    let run = f.until(waiting);
    assert_eq!(run.stages[0].gate, Some(StageGate::RunAgain));
    assert!(f.harnesses.turns.lock().is_empty());
    // The old worker's late result changes nothing.
    assert!(
        !coordinator
            .finish_stage(&stage, true, "late", unix_time())
            .unwrap()
    );
}

#[test]
fn a_command_reports_its_exit_code_output_and_time_limit() {
    let directory = std::env::temp_dir().join(format!("ion-stage-test-{}", Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let worktree = AutomationWorktree {
        path: directory.clone(),
        branch: "b".into(),
    };
    let idle = AtomicBool::new(false);
    let failing = StageCommand {
        argv: ["git", "rev-parse", "--verify", "missing-branch"]
            .map(str::to_owned)
            .to_vec(),
        timeout_seconds: 30,
    };
    let result = run_checks(&[failing.clone(), failing], &worktree, &idle).unwrap();
    assert!(!result.passed && result.summary.contains("fatal"));
    // The second command never ran.
    assert_eq!(result.summary.matches("$ git").count(), 1);

    let sleeper = if cfg!(windows) {
        vec!["ping", "-n", "30", "127.0.0.1"]
    } else {
        vec!["sleep", "30"]
    };
    let slow = StageCommand {
        argv: sleeper.into_iter().map(str::to_owned).collect(),
        timeout_seconds: 1,
    };
    let started = Instant::now();
    let result = run_checks(&[slow.clone()], &worktree, &idle).unwrap();
    assert!(!result.passed && result.summary.contains("timed out"));
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(run_checks(&[slow], &worktree, &AtomicBool::new(true)).is_err());

    let missing = StageCommand {
        argv: vec!["ion-command-that-does-not-exist".into()],
        timeout_seconds: 5,
    };
    let error = run_checks(&[missing], &worktree, &idle).err().unwrap();
    assert!(error.to_string().contains("not installed"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_verdict_is_the_last_exact_line() {
    assert_eq!(verdict("VERDICT: FAIL\nfixed\nVERDICT: PASS\n"), Some(true));
    assert_eq!(verdict("**VERDICT: FAIL**"), Some(false));
    assert_eq!(verdict("I would say VERDICT: PASS here"), None);
    assert_eq!(tail("héllo", 4), "llo");
}

/// Agents that write only their own part, in real Git worktrees.
struct Parts {
    root: PathBuf,
    clash: bool,
    folders: Mutex<Vec<PathBuf>>,
}
struct PartWriter {
    folder: PathBuf,
    events: DriverEventSender,
    clash: bool,
}
impl DriverControl for PartWriter {
    fn prompt(&self, prompt: String) {
        assert!(prompt.contains("The other parts"));
        let part = if prompt.contains("Your part:\nAPI") {
            "api"
        } else {
            "page"
        };
        let file = if self.clash { "shared" } else { part };
        std::fs::write(self.folder.join(file), part).unwrap();
        for event in [
            DriverEvent::TurnStarted,
            DriverEvent::TextDelta(format!("Wrote the {part}")),
            DriverEvent::TurnFinished {
                success: true,
                summary: None,
            },
        ] {
            self.events.send(event).unwrap();
        }
    }
    fn cancel(&self) {}
    fn respond(&self, _: String, _: String) {}
    fn rollback(&self, _: usize) -> Result<Option<ProviderResumeCursor>> {
        Ok(None)
    }
}
impl Executor for Parts {
    fn ready(&self, _: &AgentProfile) -> Result<DispatchHost> {
        Ok(DispatchHost::Local)
    }
    fn run(
        &self,
        _: &TeamCoordinator,
        _: NativeTeamStart,
        _: &Path,
        _: &DriverEventSender,
        _: &AtomicBool,
    ) -> Result<NativeTeamExit> {
        bail!("No team stage in this workflow")
    }
    fn start_harness(
        &self,
        _: ProviderKind,
        options: driver::DriverStartOptions,
        _: driver::WorkspaceContext,
        events: DriverEventSender,
    ) -> Result<driver::DriverHandle> {
        self.folders.lock().push(options.cwd.clone());
        Ok(driver::DriverHandle::from_control(Arc::new(PartWriter {
            folder: options.cwd,
            events,
            clash: self.clash,
        })))
    }
    fn create_worktree(
        &self,
        project: &Path,
        project_id: Uuid,
        run: Uuid,
        name: &str,
        base: Option<&str>,
    ) -> Result<waku_protocol::git::CreatedWorktree> {
        crate::worktree::create_in(
            project,
            &self.root.join("worktrees"),
            project_id,
            run,
            name,
            base,
        )
    }
}
/// Run stages in a new Git repository until they finish or ask something other
/// than whether their commands may run. Returns the run and its task count.
fn run_stages(
    root: &Path,
    files: &[(&str, &str)],
    agents: Vec<serde_json::Value>,
    stages: Vec<WorkflowStage>,
    executor: Arc<dyn Executor>,
    limit: Duration,
) -> (AutomationRun, usize) {
    let project_path = root.join("project");
    std::fs::create_dir_all(&project_path).unwrap();
    for (name, text) in files {
        std::fs::write(project_path.join(name), text).unwrap();
    }
    for arguments in [
        &["init", "-q", "-b", "main"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=Ion",
            "-c",
            "user.email=ion@localhost",
            "commit",
            "-qm",
            "start",
        ],
    ] {
        let status = std::process::Command::new("git")
            .args(arguments)
            .current_dir(&project_path)
            .status()
            .unwrap();
        assert!(status.success());
    }
    let path = root.join("control.db");
    let control = ControlStore::new(path.clone());
    let project = Uuid::new_v4();
    let save = |record| {
        let revision = control.load().unwrap().revision;
        control.save(revision, record).unwrap()
    };
    for agent in agents {
        save(serde_json::from_value(agent).unwrap());
    }
    let workflow = Workflow {
        id: Uuid::new_v4(),
        name: "Login".into(),
        project_id: project,
        prompt: "Make login work".into(),
        limits: None,
        stages,
    };
    let definition = workflow.id;
    let saved = save(ControlRecord::Workflow(workflow));
    let coordinator = Arc::new(TeamCoordinator::new(path));
    let id = Uuid::new_v4();
    coordinator
        .start_automation(id, definition, saved.revision, unix_time())
        .unwrap();
    let store = Arc::new(StateStore::new(root.join("tasks.db")));
    let mut state = store.load().unwrap();
    state.projects.push(Project {
        id: project,
        name: "Project".into(),
        path: project_path,
        created_at: unix_time(),
    });
    store.save(&mut state).unwrap();
    let runtime = TeamRuntime::with_executor(
        coordinator,
        store,
        Arc::new(Mutex::new(state)),
        Arc::new(DaemonSettingsStore::open(root.join("settings.json")).unwrap()),
        Default::default(),
        executor,
    );
    *runtime.publisher.lock() = Some(RuntimePublisher::for_test());
    let deadline = Instant::now() + limit;
    let mut after = None;
    let run = loop {
        runtime.tick(&mut after).unwrap();
        let run = runtime.coordinator.automation_run(id).unwrap();
        let stage = run.stages.get(usize::from(run.current_stage));
        if waiting(&run) && stage.is_some_and(|s| s.gate == Some(StageGate::Commands)) {
            runtime
                .coordinator
                .resolve_automation_gate(id, run.revision, run.current_stage, true, unix_time())
                .unwrap();
        } else if waiting(&run) || run.status == AutomationStatus::Completed {
            break run;
        }
        assert!(Instant::now() < deadline, "Workflow stalled: {run:#?}");
        thread::sleep(Duration::from_millis(50));
    };
    runtime.shutdown();
    for (_, job) in runtime.stage_jobs.lock().drain().collect::<Vec<_>>() {
        let _ = job.thread.join();
    }
    let sessions = runtime.state.lock().sessions.len();
    (run, sessions)
}
fn part(agent_id: Uuid, instructions: &str) -> StageBranch {
    StageBranch {
        agent_id,
        instructions: instructions.into(),
    }
}
/// Run one shared stage to its end or its question.
fn side_by_side(clash: bool) -> (PathBuf, AutomationRun, Vec<PathBuf>, usize) {
    let root = std::env::temp_dir().join(format!("ion-parts-test-{}", Uuid::new_v4()));
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    let agents = ids
        .iter()
        .zip(["Server", "Screen"])
        .map(|(id, name)| {
            serde_json::json!({"kind":"agent","id":id,"name":name,"expertise":"","instructions":"Work carefully","provider":"claude","model":null})
        })
        .collect();
    let stages = vec![WorkflowStage {
        title: "Build".into(),
        action: StageAction::Together {
            branches: vec![part(ids[0], "API"), part(ids[1], "Page")],
        },
        ..Default::default()
    }];
    let parts = Arc::new(Parts {
        root: root.clone(),
        clash,
        folders: Default::default(),
    });
    let (run, sessions) = run_stages(
        &root,
        &[("start", "start")],
        agents,
        stages,
        parts.clone(),
        Duration::from_secs(60),
    );
    let folders = parts.folders.lock().clone();
    (root, run, folders, sessions)
}

/// The agents installed and signed in on this computer, in throwaway folders.
struct RealAgents {
    native: crate::team_runtime::NativeExecutor,
    root: PathBuf,
}
impl Executor for RealAgents {
    fn ready(&self, agent: &AgentProfile) -> Result<DispatchHost> {
        self.native.ready(agent)
    }
    fn run(
        &self,
        _: &TeamCoordinator,
        _: NativeTeamStart,
        _: &Path,
        _: &DriverEventSender,
        _: &AtomicBool,
    ) -> Result<NativeTeamExit> {
        bail!("No team stage in this workflow")
    }
    fn start_harness(
        &self,
        provider: ProviderKind,
        options: driver::DriverStartOptions,
        workspace: driver::WorkspaceContext,
        events: DriverEventSender,
    ) -> Result<driver::DriverHandle> {
        self.native
            .start_harness(provider, options, workspace, events)
    }
    fn create_worktree(
        &self,
        project: &Path,
        project_id: Uuid,
        run: Uuid,
        name: &str,
        base: Option<&str>,
    ) -> Result<waku_protocol::git::CreatedWorktree> {
        let worktrees = self.root.join("worktrees");
        crate::worktree::create_in(project, &worktrees, project_id, run, name, base)
    }
}

/// One real loop: two agents build side by side, a command checks the result
/// and an agent reviews it. It spends a little of the signed-in plans.
#[test]
#[ignore = "Uses the Claude Code and Codex signed in on this computer"]
fn real_agents_build_side_by_side_then_check_and_review() {
    let root = std::env::temp_dir().join(format!("ion-real-test-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let (claude, codex) = (Uuid::new_v4(), Uuid::new_v4());
    let agent = |id: Uuid, name: &str, provider: &str, model: Option<&str>| {
        serde_json::json!({"kind":"agent","id":id,"name":name,"expertise":"","instructions":"Do only what is asked. Be brief.","provider":provider,"model":model,
            "access":{"workspaceRead":true,"workspaceWrite":true,"shell":false,"network":false,"appActions":[]}})
    };
    let stages = vec![
        WorkflowStage {
            title: "Build".into(),
            action: StageAction::Together {
                branches: vec![
                    part(
                        claude,
                        "Create add.py in the top folder with a function add(a, b) that returns the sum.",
                    ),
                    part(
                        codex,
                        "Create subtract.py in the top folder with a function subtract(a, b) that returns a minus b.",
                    ),
                ],
            },
            ..Default::default()
        },
        WorkflowStage {
            title: "Check".into(),
            action: StageAction::Check {
                commands: StageCommand::parse("python check.py", 60).unwrap(),
            },
            transition: WorkflowTransition::OnResult {
                on_pass: WorkflowTarget::Stage { index: 2 },
                on_fail: WorkflowTarget::Stage { index: 0 },
            },
            max_rounds: Some(1),
            ..Default::default()
        },
        WorkflowStage {
            title: "Review".into(),
            instructions:
                "Read add.py and subtract.py. They pass when each function does what its name says."
                    .into(),
            action: StageAction::Agent { agent_id: claude },
            transition: WorkflowTransition::OnResult {
                on_pass: WorkflowTarget::Finish,
                on_fail: WorkflowTarget::Stage { index: 0 },
            },
            max_rounds: Some(1),
            ..Default::default()
        },
    ];
    let settings = Arc::new(DaemonSettingsStore::open(root.join("native.json")).unwrap());
    let executor = Arc::new(RealAgents {
        native: crate::team_runtime::NativeExecutor::new(settings),
        root: root.clone(),
    });
    let check = "from add import add\nfrom subtract import subtract\nassert add(2, 3) == 5 and subtract(5, 3) == 2\nprint('ok')\n";
    let (run, sessions) = run_stages(
        &root,
        &[("check.py", check)],
        vec![
            agent(claude, "Claude", "claude", Some("haiku")),
            agent(
                codex,
                "Codex",
                "codex",
                std::env::var("ION_TEST_CODEX_MODEL").ok().as_deref(),
            ),
        ],
        stages,
        executor,
        Duration::from_secs(600),
    );
    for stage in &run.stages {
        println!("{}: {:?}", stage.title, stage.outcome);
    }
    assert_eq!(run.status, AutomationStatus::Completed, "{:?}", run.reason);
    assert!(sessions >= 3);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn agents_side_by_side_get_their_own_copies_and_their_work_is_joined() {
    let (root, run, folders, sessions) = side_by_side(false);
    assert_eq!(run.status, AutomationStatus::Completed, "{:?}", run.reason);
    assert_eq!((folders.len(), sessions), (2, 2));
    assert_ne!(folders[0], folders[1]);
    let joined = run.worktree.unwrap().path;
    assert!(!folders.contains(&joined));
    assert_eq!(std::fs::read_to_string(joined.join("api")).unwrap(), "api");
    assert_eq!(
        std::fs::read_to_string(joined.join("page")).unwrap(),
        "page"
    );
    let summary = &run.stages[0].outcome.as_ref().unwrap().summary;
    assert!(summary.contains("Server:\nWrote the api") && summary.contains("Screen:\n"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn agents_side_by_side_that_clash_leave_the_run_unchanged_and_ask() {
    let (root, run, folders, _) = side_by_side(true);
    assert_eq!(run.stages[0].gate, Some(StageGate::RunAgain));
    let reason = run.reason.unwrap();
    assert!(
        reason.contains("same lines") && reason.contains("shared"),
        "{reason}"
    );
    assert!(!run.worktree.unwrap().path.join("shared").exists());
    // Both agents' work is still there to look at.
    assert!(folders.iter().all(|folder| folder.join("shared").exists()));
    let _ = std::fs::remove_dir_all(root);
}
