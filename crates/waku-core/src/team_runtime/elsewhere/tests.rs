//! Two computers in one process: each has its own store, and they talk through
//! a real daemon connection.
use super::*;
use crate::control::ControlStore;
use crate::driver::DriverControl;
use crate::server::{Backend, EventSink, ServerOptions, serve};
use std::net::TcpListener;
use waku_protocol::board::*;
use waku_protocol::control::ControlRecord;

/// Changes files, asks once, and finishes when it is told to.
struct Maker {
    cwd: PathBuf,
    events: DriverEventSender,
    go: Arc<AtomicBool>,
    answered: Arc<AtomicBool>,
}
impl DriverControl for Maker {
    fn prompt(&self, prompt: String) {
        let send = |event| self.events.send(event).unwrap();
        send(DriverEvent::Connected {
            provider_cursor: Some(ProviderResumeCursor::Claude {
                session_id: "only here".into(),
                resume_at: None,
            }),
        });
        send(DriverEvent::TurnStarted);
        send(DriverEvent::TextDelta("Working on it. ".into()));
        assert_eq!(
            std::fs::read_to_string(self.cwd.join("notes.txt")).unwrap(),
            "from home"
        );
        assert!(prompt.contains("Add login"));
        std::fs::write(self.cwd.join("login.ts"), "export {}\n").unwrap();
        std::fs::remove_file(self.cwd.join("notes.txt")).unwrap();
        let (events, go) = (self.events.clone(), self.go.clone());
        thread::spawn(move || {
            while !go.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(10));
            }
            let _ = events.send(DriverEvent::TextDelta("Login works".into()));
            let _ = events.send(DriverEvent::TurnFinished {
                success: true,
                summary: None,
            });
        });
    }
    fn cancel(&self) {
        let _ = self.events.send(DriverEvent::TurnFinished {
            success: false,
            summary: None,
        });
    }
    fn respond(&self, request: String, answer: String) {
        assert_eq!((request.as_str(), answer.as_str()), ("question", "yes"));
        self.answered.store(true, Ordering::Release);
    }
    fn rollback(&self, _: usize) -> Result<Option<ProviderResumeCursor>> {
        Ok(None)
    }
}
struct Makers {
    root: PathBuf,
    go: Arc<AtomicBool>,
    answered: Arc<AtomicBool>,
    starts: Mutex<Vec<PathBuf>>,
    /// Nothing may run on the computer that gives the work away.
    allowed: bool,
}
impl Executor for Makers {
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
        bail!("No team work here")
    }
    fn start_harness(
        &self,
        _: ProviderKind,
        options: driver::DriverStartOptions,
        _: driver::WorkspaceContext,
        events: DriverEventSender,
    ) -> Result<driver::DriverHandle> {
        assert!(self.allowed, "the agent started on the wrong computer");
        self.starts.lock().push(options.cwd.clone());
        Ok(driver::DriverHandle::from_control(Arc::new(Maker {
            cwd: options.cwd,
            events,
            go: self.go.clone(),
            answered: self.answered.clone(),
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
        crate::worktree::create_in(project, &self.root, project_id, run, name, base)
    }
}

fn runtime(directory: &Path, executor: Arc<dyn Executor>) -> Arc<TeamRuntime> {
    let store = Arc::new(StateStore::new(directory.join("tasks.db")));
    let state = store.load().unwrap();
    TeamRuntime::with_executor(
        Arc::new(TeamCoordinator::new(directory.join("control.db"))),
        store,
        Arc::new(Mutex::new(state)),
        Arc::new(DaemonSettingsStore::open(directory.join("settings.json")).unwrap()),
        Default::default(),
        executor,
    )
}

/// The daemon over there, as far as it is needed here.
struct Host(Arc<TeamRuntime>);
impl Backend for Host {
    fn start(&self, publisher: RuntimePublisher) -> Result<()> {
        *self.0.publisher.lock() = Some(publisher);
        Ok(())
    }
    fn handle(&self, request: waku_protocol::Request, _: EventSink) -> Result<ResponsePayload> {
        Ok(match request.command {
            Command::GetSettings => ResponsePayload::Settings {
                settings: Default::default(),
            },
            Command::Errand { request } => ResponsePayload::Errand {
                reply: self.0.errand(request)?,
            },
            Command::HydrateSession { session_id } => ResponsePayload::Session {
                session: self
                    .0
                    .state
                    .lock()
                    .sessions
                    .iter()
                    .find(|session| session.id == session_id)
                    .cloned(),
            },
            Command::Respond {
                request_id,
                option_id,
            } => {
                let sessions = self.0.harness_sessions.lock();
                sessions[&request.session_id]
                    .1
                    .respond(request_id, option_id);
                ResponsePayload::Ack
            }
            other => bail!("Not expected here: {other:?}"),
        })
    }
}

struct Two {
    folder: PathBuf,
    there: Arc<TeamRuntime>,
    makers: Arc<Makers>,
    address: String,
    token: String,
    shutdown: Arc<AtomicBool>,
    server: Option<JoinHandle<()>>,
    project: Uuid,
    agent: Uuid,
}
impl Two {
    fn new() -> Self {
        let makers = Arc::new(Makers {
            root: PathBuf::new(),
            go: Arc::default(),
            answered: Arc::default(),
            starts: Mutex::default(),
            allowed: true,
        });
        Self::with(makers.clone(), makers)
    }
    fn with(makers: Arc<Makers>, executor: Arc<dyn Executor>) -> Self {
        let folder = std::env::temp_dir().join(format!("ion-away-{}", Uuid::new_v4()));
        let (home, away) = (folder.join("home"), folder.join("away"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        crate::delivery::create_project(&home.join("project"), "Trailhead").unwrap();
        std::fs::write(home.join("project/notes.txt"), "from home").unwrap();
        std::fs::write(home.join("project/.env"), "KEY=secret").unwrap();
        let git = |arguments: &[&str]| {
            let output = crate::command_env::plain_command("git")
                .args(["-c", "user.name=Ion", "-c", "user.email=ion@localhost"])
                .args(arguments)
                .current_dir(home.join("project"))
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "Notes"]);
        let (project, agent) = (Uuid::new_v4(), Uuid::new_v4());
        let control = ControlStore::new(home.join("control.db"));
        control
            .save(
                0,
                serde_json::from_value::<ControlRecord>(serde_json::json!({
                    "kind":"agent","id":agent,"name":"Builder","expertise":"","instructions":"Work carefully",
                    "provider":"claude","accountId":Uuid::new_v4(),"model":null,
                    "execution":{"computer":Uuid::new_v4()},
                }))
                .unwrap(),
            )
            .unwrap();
        let store = StateStore::new(home.join("tasks.db"));
        let mut state = store.load().unwrap();
        state.projects.push(Project {
            id: project,
            name: "Trailhead".into(),
            path: home.join("project"),
            created_at: unix_time(),
        });
        store.save(&mut state).unwrap();
        drop(store);

        let there = runtime(&away, executor);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let shutdown = Arc::new(AtomicBool::new(false));
        let (host, stop) = (Arc::new(Host(there.clone())), shutdown.clone());
        let server = thread::spawn(move || {
            let options = ServerOptions {
                allowed_origins: Default::default(),
                allow_shutdown: false,
            };
            serve(listener, "secret".into(), host, stop, options).unwrap();
        });
        Self {
            folder,
            there,
            makers,
            address,
            token: "secret".into(),
            shutdown,
            server: Some(server),
            project,
            agent,
        }
    }
    /// This computer, as it is after Ion starts.
    fn home(&self) -> Arc<TeamRuntime> {
        self.home_with(Arc::new(Makers {
            root: self.folder.join("worktrees"),
            go: Arc::default(),
            answered: Arc::default(),
            starts: Mutex::default(),
            allowed: false,
        }))
    }
    fn home_with(&self, executor: Arc<dyn Executor>) -> Arc<TeamRuntime> {
        let mut home = runtime(&self.folder.join("home"), executor);
        let (address, token) = (self.address.clone(), self.token.clone());
        Arc::get_mut(&mut home).unwrap().elsewhere =
            Arc::new(Elsewhere::with(Box::new(move |_| {
                Ok(Reached {
                    name: "Server".into(),
                    supervisor: DaemonSupervisor::connect(&address, token.clone())?,
                    _link: None,
                })
            })));
        home.start(RuntimePublisher::for_test()).unwrap();
        home
    }
    fn add(&self, home: &TeamRuntime) -> Uuid {
        let edit = BoardTaskEdit {
            id: Uuid::new_v4(),
            project_id: self.project,
            goal_id: None,
            parent_id: None,
            title: "Add login".into(),
            detail: String::new(),
            owner: Some(self.agent),
        };
        home.control
            .save_board_task(&edit, None, true, unix_time())
            .unwrap();
        home.wake();
        edit.id
    }
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < deadline, "Still waiting until {what}");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
impl Drop for Two {
    fn drop(&mut self) {
        self.makers.go.store(true, Ordering::Release);
        self.shutdown.store(true, Ordering::Release);
        self.there.shutdown();
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
fn task(home: &TeamRuntime, id: Uuid) -> BoardTask {
    home.control.board_task(id).unwrap()
}
fn said(home: &TeamRuntime, thread: Uuid) -> String {
    let mut state = home.state.lock();
    let Some(session) = state.session_mut(thread) else {
        return String::new();
    };
    session
        .messages
        .iter()
        .filter(|message| message.role == MessageRole::Assistant)
        .map(|message| message.content.as_str())
        .collect()
}
/// The task's own files here, which a person then looks at.
fn work_folder(home: &TeamRuntime, thread: Uuid) -> PathBuf {
    let mut state = home.state.lock();
    match &state.session_mut(thread).unwrap().workspace {
        SessionWorkspace::Worktree { path, .. } => path.clone(),
        other => panic!("{other:?}"),
    }
}
fn stop(home: Arc<TeamRuntime>) {
    home.shutdown();
    let scheduler = home.scheduler.lock().take();
    if let Some(scheduler) = scheduler {
        let _ = scheduler.join();
    }
    let jobs: Vec<_> = home.board_jobs.lock().drain().collect();
    for (_, job) in jobs {
        job.join();
    }
}

#[test]
fn an_agent_works_on_another_computer_and_its_files_come_back() {
    let two = Two::new();
    let home = two.home();
    let id = two.add(&home);
    // Its words arrive while it works, and an answer from here reaches it.
    two.until("the first words are here", || {
        task(&home, id)
            .thread
            .is_some_and(|thread| said(&home, thread).contains("Working on it"))
    });
    let thread = task(&home, id).thread.unwrap();
    home.harness_sessions.lock()[&thread]
        .1
        .respond("question".into(), "yes".into());
    two.until("the answer is there", || {
        two.makers.answered.load(Ordering::Acquire)
    });
    let copy = two.makers.starts.lock()[0].clone();
    assert!(copy.starts_with(two.folder.join("away")));
    assert!(!copy.join(".env").exists(), "secrets stay home");
    assert_eq!(
        two.there
            .state
            .lock()
            .projects
            .iter()
            .map(|project| project.name.clone())
            .collect::<Vec<_>>(),
        ["Trailhead"]
    );

    two.makers.go.store(true, Ordering::Release);
    two.until("it is ready to review", || {
        task(&home, id).state == BoardState::Review
    });
    assert!(said(&home, thread).ends_with("Login works"));
    let work = work_folder(&home, thread);
    assert!(work.join("login.ts").is_file() && !work.join("notes.txt").exists());
    // Only the task's own copy changed; the project waits for a yes.
    assert!(!two.folder.join("home/project/login.ts").exists());
    // A session of the other computer can never be continued here by mistake.
    assert!(
        home.state
            .lock()
            .session_mut(thread)
            .unwrap()
            .provider_cursor
            .is_none()
    );
    two.until("nothing is left over there", || !copy.exists());
    assert!(
        home.control
            .errands_to_pick_up::<Away>()
            .unwrap()
            .is_empty()
    );
    stop(home);
}

#[test]
fn work_goes_on_while_this_computer_is_off_and_is_collected_later() {
    let two = Two::new();
    let home = two.home();
    let id = two.add(&home);
    two.until("it works there", || !two.makers.starts.lock().is_empty());
    two.until("this computer knows how to collect it", || {
        task(&home, id)
            .thread
            .is_some_and(|thread| said(&home, thread).contains("Working on it"))
    });
    let thread = task(&home, id).thread.unwrap();
    stop(home);
    assert!(
        two.there.errand_jobs.lock().len() == 1,
        "it was not stopped"
    );

    let home = two.home();
    assert_eq!(task(&home, id).state, BoardState::Working);
    two.makers.go.store(true, Ordering::Release);
    two.until("it is ready to review", || {
        task(&home, id).state == BoardState::Review
    });
    assert_eq!(task(&home, id).thread, Some(thread));
    assert_eq!(said(&home, thread), "Working on it. Login works");
    assert!(work_folder(&home, thread).join("login.ts").is_file());
    assert_eq!(
        two.makers.starts.lock().len(),
        1,
        "nobody started it a second time"
    );
    stop(home);
}

#[test]
fn stopping_reaches_the_other_computer() {
    let two = Two::new();
    let home = two.home();
    let id = two.add(&home);
    two.until("it works there", || !two.makers.starts.lock().is_empty());
    two.until("it can be stopped", || {
        task(&home, id)
            .thread
            .is_some_and(|thread| said(&home, thread).contains("Working on it"))
    });
    home.stop_board_task(id).unwrap();
    two.until("it is with a person", || {
        task(&home, id).state == BoardState::Blocked
    });
    assert_eq!(
        task(&home, id).note.as_deref(),
        Some("The agent was stopped")
    );
    // What it did so far is not lost.
    let work = work_folder(&home, task(&home, id).thread.unwrap());
    assert!(work.join("login.ts").is_file());
    stop(home);
}

/// The harnesses installed here, with worktrees that are cleaned up again.
struct Real {
    native: NativeExecutor,
    root: PathBuf,
}
impl Real {
    fn new(root: &Path) -> Arc<Self> {
        let settings = root.join(format!("real-{}.json", Uuid::new_v4()));
        Arc::new(Self {
            native: NativeExecutor::new(Arc::new(DaemonSettingsStore::open(settings).unwrap())),
            root: root.join("worktrees"),
        })
    }
}
impl Executor for Real {
    fn ready(&self, profile: &AgentProfile) -> Result<DispatchHost> {
        self.native.ready(profile)
    }
    fn run(
        &self,
        _: &TeamCoordinator,
        _: NativeTeamStart,
        _: &Path,
        _: &DriverEventSender,
        _: &AtomicBool,
    ) -> Result<NativeTeamExit> {
        bail!("No team work here")
    }
    fn prepared(&self, folder: &Path, agent: &AgentProfile) -> Result<()> {
        self.native.prepared(folder, agent)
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
        crate::worktree::create_in(project, &self.root, project_id, run, name, base)
    }
}

/// A real crew of two: one makes something small on the other computer, the
/// other reviews it here, and the result arrives in the project. It spends a
/// little of the signed-in plan.
#[test]
#[ignore = "Uses the Claude Code signed in on this computer"]
fn a_real_crew_delivers_from_another_computer() {
    use waku_protocol::agency::*;
    let scratch = std::env::temp_dir().join(format!("ion-real-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&scratch).unwrap();
    let unused = Arc::new(Makers {
        root: PathBuf::new(),
        go: Arc::default(),
        answered: Arc::default(),
        starts: Mutex::default(),
        allowed: false,
    });
    let two = Two::with(unused, Real::new(&scratch));
    let home = two.home_with(Real::new(&scratch));
    let plan = Blueprint::parse(
        r#"{"roles":[{"role":"lead","name":"Lead","expertise":"","instructions":"You review short texts.","strength":"fast"},
                     {"role":"maker","name":"Maker","reportsTo":"lead","expertise":"","instructions":"You write short texts.","strength":"fast","may":["write","commands"]}],
            "tasks":[{"key":"a","stage":"idea","role":"maker","title":"Write trail.txt","detail":"Create the file trail.txt with exactly one line: Every trail starts with one step. Change nothing else."}]}"#,
    )
    .unwrap();
    home.control
        .start_agency(
            &AgencyStart {
                project_id: two.project,
                idea: "One line about trails".into(),
                from: Stage::Idea,
                autonomy: Autonomy::EveryStage,
                harnesses: vec![AgencyHarness {
                    provider: ProviderKind::Claude,
                    account_id: None,
                    model: None,
                }],
            },
            &plan,
            unix_time(),
        )
        .unwrap();
    // The scheduler may have been faster; then the task simply ran here.
    let records = home.control.load().unwrap();
    let mut maker = records
        .records
        .iter()
        .find_map(|record| match record {
            ControlRecord::Agent(agent) if agent.name == "Maker" => Some(agent.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(maker.model.as_deref(), Some("haiku"));
    maker.execution.computer = Some(Uuid::new_v4());
    home.control
        .save(records.revision, ControlRecord::Agent(maker))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(300);
    let board = loop {
        let board = home.control.board(None, unix_time()).unwrap();
        if board.agencies[0].waiting
            || board
                .tasks
                .iter()
                .any(|task| task.state == BoardState::Blocked)
        {
            break board;
        }
        assert!(Instant::now() < deadline, "stalled: {board:#?}");
        thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(board.tasks[0].state, BoardState::Done, "{board:#?}");
    let line = std::fs::read_to_string(two.folder.join("home/project/trail.txt")).unwrap();
    println!("Delivered: {line}");
    assert_eq!(line.trim(), "Every trail starts with one step.");
    let worked_there = two
        .there
        .state
        .lock()
        .sessions
        .iter()
        .any(|session| Some(session.id) == board.tasks[0].thread);
    println!("Worked on the other computer: {worked_there}");
    assert!(worked_there);
    stop(home);
    let _ = std::fs::remove_dir_all(scratch);
}

/// The same with a daemon of another operating system. Start one there with a
/// model server under `ION_TEST_MODEL_URL` that writes `from-linux.txt`, and
/// give its address and key.
#[test]
#[ignore = "Uses the daemon named in ION_TEST_DAEMON"]
fn a_daemon_on_another_system_works_for_this_one() {
    let setting = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("Set {name}"));
    let (address, token) = (setting("ION_TEST_DAEMON"), setting("ION_TEST_DAEMON_TOKEN"));
    let mut two = Two::new();
    let there = DaemonSupervisor::connect(&address, token.clone()).unwrap();
    let server = Uuid::new_v4();
    let saved = there.client().request(
        Uuid::nil(),
        Uuid::nil(),
        serde_json::from_value(serde_json::json!({"type":"saveModelServer","server":{
            "id":server,"name":"Stand-in","baseUrl":setting("ION_TEST_MODEL_URL"),"hasKey":false,
            "models":["stand-in"],"contextTokens":32768},"key":null}))
        .unwrap(),
    );
    assert!(
        matches!(saved, Ok(ResponsePayload::ModelServers { .. })),
        "{saved:?}"
    );
    two.address = address;
    two.token = token;
    let home = two.home();
    // Nested folders and scripts must survive the way there and back.
    let project = two.folder.join("home/project");
    std::fs::create_dir_all(project.join("src/ünï code")).unwrap();
    std::fs::write(project.join("src/ünï code/a.ts"), "export {}\r\n").unwrap();
    for arguments in [
        &["add", "-A"][..],
        &[
            "-c",
            "user.name=Ion",
            "-c",
            "user.email=ion@localhost",
            "commit",
            "-q",
            "-m",
            "More",
        ],
    ] {
        let done = crate::command_env::plain_command("git")
            .args(arguments)
            .current_dir(&project)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }
    let records = home.control.load().unwrap();
    let mut agent = records
        .records
        .iter()
        .find_map(|record| match record {
            ControlRecord::Agent(agent) => Some(agent.clone()),
            _ => None,
        })
        .unwrap();
    agent.provider = ProviderKind::Nebius;
    agent.account_id = None;
    agent.model = Some(crate::model_servers::model_id(server, "stand-in"));
    agent.access.workspace_write = true;
    home.control
        .save(records.revision, ControlRecord::Agent(agent))
        .unwrap();
    // Twice, so that the second time sends only what is new.
    for round in 0..2 {
        let id = two.add(&home);
        two.until("it is ready to review", || {
            let task = task(&home, id);
            assert_ne!(task.state, BoardState::Blocked, "{task:?}");
            task.state == BoardState::Review
        });
        let thread = task(&home, id).thread.unwrap();
        let work = work_folder(&home, thread);
        let line = std::fs::read_to_string(work.join("from-linux.txt")).unwrap();
        println!("Round {round}, written on: {}", line.trim());
        assert_eq!(said(&home, thread).trim(), "Written on Linux.");
        assert!(work.join("src/ünï code/a.ts").is_file());
        let changed = crate::command_env::plain_command("git")
            .args(["status", "--short"])
            .current_dir(&work)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&changed.stdout).trim(),
            "A  from-linux.txt",
            "nothing else may differ, such as line endings"
        );
    }
    stop(home);
}
