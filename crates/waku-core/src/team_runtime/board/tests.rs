use super::*;
use crate::{control::ControlStore, driver::DriverControl};
use waku_protocol::{board::*, control::ControlRecord};

/// Answers every message, or holds it until it is told to stop.
struct Agent {
    events: DriverEventSender,
    seen: Arc<Mutex<Vec<String>>>,
    hold: bool,
}
impl DriverControl for Agent {
    fn prompt(&self, prompt: String) {
        self.seen.lock().push(prompt);
        self.events
            .send(DriverEvent::Connected {
                provider_cursor: Some(ProviderResumeCursor::Claude {
                    session_id: "saved".into(),
                    resume_at: None,
                }),
            })
            .unwrap();
        self.events.send(DriverEvent::TurnStarted).unwrap();
        if self.hold {
            return;
        }
        self.events
            .send(DriverEvent::TextDelta("Login works; 4 tests pass".into()))
            .unwrap();
        self.events
            .send(DriverEvent::TurnFinished {
                success: true,
                summary: None,
            })
            .unwrap();
    }
    fn cancel(&self) {
        let _ = self.events.send(DriverEvent::TurnFinished {
            success: false,
            summary: None,
        });
    }
    fn respond(&self, _: String, _: String) {}
    fn rollback(&self, _: usize) -> Result<Option<ProviderResumeCursor>> {
        Ok(None)
    }
}
#[derive(Default)]
struct Agents {
    seen: Arc<Mutex<Vec<String>>>,
    starts: Mutex<Vec<(ProviderKind, PathBuf, bool)>>,
    hold: AtomicBool,
}
impl Executor for Agents {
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
        provider: ProviderKind,
        options: driver::DriverStartOptions,
        workspace: driver::WorkspaceContext,
        events: DriverEventSender,
    ) -> Result<driver::DriverHandle> {
        assert!(workspace.usage_only, "board agents get no extra Ion tools");
        self.starts
            .lock()
            .push((provider, options.cwd, options.provider_cursor.is_some()));
        Ok(driver::DriverHandle::from_control(Arc::new(Agent {
            events,
            seen: self.seen.clone(),
            hold: self.hold.load(Ordering::Acquire),
        })))
    }
}
struct Fixture {
    directory: PathBuf,
    runtime: Arc<TeamRuntime>,
    agents: Arc<Agents>,
    project: Uuid,
    writer: Uuid,
    reviewer: Uuid,
    limit: Duration,
}
impl Fixture {
    fn new() -> Self {
        let agents = Arc::new(Agents::default());
        Self::with(agents.clone(), agents, None, Duration::from_secs(60))
    }
    fn with(
        agents: Arc<Agents>,
        executor: Arc<dyn Executor>,
        model: Option<&str>,
        limit: Duration,
    ) -> Self {
        let directory = std::env::temp_dir().join(format!("ion-board-run-{}", Uuid::new_v4()));
        std::fs::create_dir_all(directory.join("project")).unwrap();
        let path = directory.join("control.db");
        let control = ControlStore::new(path.clone());
        let (project, writer, reviewer) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        for (id, name, provider) in [
            (writer, "Writer", ProviderKind::Claude),
            (reviewer, "Reviewer", ProviderKind::Codex),
        ] {
            let agent = serde_json::json!({"kind":"agent","id":id,"name":name,"expertise":"","instructions":format!("You are the {name}"),
                "provider":provider,"model":model,"maxParallelTasks":1});
            control
                .save(
                    control.load().unwrap().revision,
                    serde_json::from_value::<ControlRecord>(agent).unwrap(),
                )
                .unwrap();
        }
        let store = Arc::new(StateStore::new(directory.join("tasks.db")));
        let mut state = store.load().unwrap();
        state.projects.push(Project {
            id: project,
            name: "Project".into(),
            path: directory.join("project"),
            created_at: unix_time(),
        });
        store.save(&mut state).unwrap();
        let runtime = TeamRuntime::with_executor(
            Arc::new(TeamCoordinator::new(path)),
            store,
            Arc::new(Mutex::new(state)),
            Arc::new(DaemonSettingsStore::open(directory.join("settings.json")).unwrap()),
            Default::default(),
            executor,
        );
        *runtime.publisher.lock() = Some(RuntimePublisher::for_test());
        Self {
            directory,
            runtime,
            agents,
            project,
            writer,
            reviewer,
            limit,
        }
    }
    fn add(&self, title: &str, owner: Uuid) -> BoardTask {
        let edit = BoardTaskEdit {
            id: Uuid::new_v4(),
            project_id: self.project,
            goal_id: None,
            parent_id: None,
            title: title.into(),
            detail: "Use the existing form".into(),
            owner: Some(owner),
        };
        self.runtime
            .control
            .save_board_task(&edit, None, true, unix_time())
            .unwrap()
    }
    fn get(&self, id: Uuid) -> BoardTask {
        let board = self.runtime.control.board(None, unix_time()).unwrap();
        board.tasks.into_iter().find(|task| task.id == id).unwrap()
    }
    fn until(&self, id: Uuid, done: impl Fn(&BoardTask) -> bool) -> BoardTask {
        let deadline = Instant::now() + self.limit;
        loop {
            self.runtime.poll_board().unwrap();
            let task = self.get(id);
            if done(&task) {
                return task;
            }
            assert!(Instant::now() < deadline, "Task stalled: {task:#?}");
            thread::sleep(Duration::from_millis(20));
        }
    }
    fn send(&self, task: &BoardTask, message: Option<&str>) {
        self.runtime
            .control
            .move_board_task(
                task.id,
                task.revision,
                BoardState::Ready,
                message,
                unix_time(),
            )
            .unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.runtime.shutdown();
        let jobs: Vec<_> = self.runtime.board_jobs.lock().drain().collect();
        for (_, job) in jobs {
            let _ = job.thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
fn in_review(task: &BoardTask) -> bool {
    task.state == BoardState::Review
}

#[test]
fn a_task_keeps_one_conversation_until_it_is_accepted() {
    let f = Fixture::new();
    let task = f.add("Add login", f.writer);
    let task = f.until(task.id, in_review);
    assert_eq!(task.note.as_deref(), Some("Login works; 4 tests pass"));
    let thread = task.thread.unwrap();
    f.send(&task, Some("Also remember the user"));
    let task = f.until(task.id, in_review);
    assert_eq!(task.thread, Some(thread));
    let seen = f.agents.seen.lock().clone();
    assert!(seen[0].contains("You are the Writer") && seen[0].contains("Use the existing form"));
    assert!(seen[1].contains("Also remember the user"));
    assert!(!seen[1].contains("You are the Writer"));
    // The second start resumes the saved conversation in the same folder.
    let starts = f.agents.starts.lock().clone();
    assert_eq!((starts[0].2, starts[1].2), (false, true));
    assert_eq!(starts[0].1, starts[1].1);
    let state = f.runtime.state.lock();
    let session = state.sessions.iter().find(|s| s.id == thread).unwrap();
    assert_eq!(session.title, "#1 Add login");
    assert_eq!(session.turns.len(), 2);
}

#[test]
fn a_new_owner_starts_fresh_with_a_note_about_the_earlier_work() {
    let f = Fixture::new();
    let task = f.add("Add login", f.writer);
    let first = f.until(task.id, in_review);
    let edit = BoardTaskEdit {
        id: first.id,
        project_id: f.project,
        goal_id: None,
        parent_id: None,
        title: first.title.clone(),
        detail: first.detail.clone(),
        owner: Some(f.reviewer),
    };
    f.runtime
        .control
        .save_board_task(&edit, Some(first.revision), true, unix_time())
        .unwrap();
    let second = f.until(task.id, in_review);
    assert_ne!(first.thread, second.thread);
    let seen = f.agents.seen.lock().clone();
    assert!(seen[1].contains("You are the Reviewer"));
    assert!(seen[1].contains("Login works; 4 tests pass"));
    let starts = f.agents.starts.lock().clone();
    assert_eq!((starts[1].0, starts[1].2), (ProviderKind::Codex, false));
}

#[test]
fn stopping_an_agent_leaves_its_task_for_a_person() {
    let f = Fixture::new();
    f.agents.hold.store(true, Ordering::Release);
    let task = f.add("Long job", f.writer);
    let other = f.add("Next job", f.reviewer);
    f.until(task.id, |_| f.agents.seen.lock().len() == 1);
    // Without Git both would edit the same files, so the second one waits.
    for _ in 0..5 {
        f.runtime.poll_board().unwrap();
    }
    assert_eq!(f.get(other.id).state, BoardState::Ready);
    f.runtime.stop_board_task(task.id).unwrap();
    let task = f.until(task.id, |task| task.state == BoardState::Blocked);
    assert_eq!(task.note.as_deref(), Some("The agent was stopped"));
    f.agents.hold.store(false, Ordering::Release);
    f.until(other.id, in_review);
    assert!(f.runtime.stop_board_task(task.id).is_err());
}

#[test]
fn every_start_counts_toward_the_agents_budget() {
    let f = Fixture::new();
    let budget = WorkBudget {
        runs: Some(1),
        ..Default::default()
    };
    f.runtime
        .control
        .save_work_budget(BudgetScope::Agent, f.writer, &budget)
        .unwrap();
    let first = f.add("First", f.writer);
    f.until(first.id, in_review);
    let second = f.add("Second", f.writer);
    let second = f.until(second.id, |task| task.state == BoardState::Blocked);
    assert!(second.note.unwrap().contains("budget"));
    assert_eq!(f.agents.starts.lock().len(), 1);
}

/// A real agent takes a task, answers, remembers it after feedback, and the
/// task is accepted. It spends a little of the signed-in plan.
#[test]
#[ignore = "Uses the Claude Code signed in on this computer"]
fn a_real_agent_returns_a_board_task_that_is_then_accepted() {
    let settings = std::env::temp_dir().join(format!("ion-board-real-{}.json", Uuid::new_v4()));
    let store = Arc::new(DaemonSettingsStore::open(settings.clone()).unwrap());
    let f = Fixture::with(
        Arc::default(),
        Arc::new(crate::team_runtime::NativeExecutor::new(store)),
        Some("haiku"),
        Duration::from_secs(180),
    );
    let task = f.add(
        "Name one primary color, in one word. Use no tools.",
        f.writer,
    );
    let task = f.until(task.id, in_review);
    let color = task.note.clone().unwrap().to_lowercase();
    println!("First answer: {color}");
    let color = ["red", "yellow", "blue"]
        .into_iter()
        .find(|name| color.contains(name))
        .expect("a primary color");
    f.send(
        &task,
        Some("Which color did you name before? Answer in one word."),
    );
    let task = f.until(task.id, in_review);
    let again = task.note.clone().unwrap().to_lowercase();
    println!("After feedback: {again}");
    assert!(again.contains(color), "the conversation was not resumed");
    let done = f
        .runtime
        .control
        .move_board_task(task.id, task.revision, BoardState::Done, None, unix_time())
        .unwrap();
    assert_eq!(done.state, BoardState::Done);
    let _ = std::fs::remove_file(settings);
}
