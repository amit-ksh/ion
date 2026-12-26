use super::*;
use crate::{control::ControlStore, driver::DriverControl};
use waku_protocol::agency::*;
use waku_protocol::board::BoardState;

/// Makes one file per task and passes everything, except that the first
/// review of the first task finds something.
struct Worker {
    events: DriverEventSender,
    folder: PathBuf,
    seen: Arc<Mutex<Vec<String>>>,
}
impl DriverControl for Worker {
    fn prompt(&self, prompt: String) {
        let answer = if prompt.contains("VERDICT: PASS") {
            let first = !self.seen.lock().iter().any(|p| p.contains("VERDICT: PASS"));
            if first {
                "notes.md: say who it is for\nVERDICT: FAIL"
            } else {
                "Fine.\nVERDICT: PASS"
            }
        } else {
            let title = prompt
                .lines()
                .find(|l| l.starts_with("Your task"))
                .unwrap_or("again");
            let mut notes =
                std::fs::read_to_string(self.folder.join("notes.md")).unwrap_or_default();
            notes += &format!("{title}\n");
            std::fs::write(self.folder.join("notes.md"), notes).unwrap();
            "I wrote notes.md"
        };
        self.seen.lock().push(prompt);
        for event in [
            DriverEvent::Connected {
                provider_cursor: Some(ProviderResumeCursor::Claude {
                    session_id: "saved".into(),
                    resume_at: None,
                }),
            },
            DriverEvent::TurnStarted,
            DriverEvent::TextDelta(answer.into()),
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
#[derive(Default)]
struct Workers {
    seen: Arc<Mutex<Vec<String>>>,
}
impl Executor for Workers {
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
    fn create_worktree(
        &self,
        project: &Path,
        _: Uuid,
        run: Uuid,
        _: &str,
        _: Option<&str>,
    ) -> Result<waku_protocol::git::CreatedWorktree> {
        // Beside the project, not in the user's own worktree folder.
        let path = project.with_file_name(format!("work-{run}"));
        let branch = format!("task-{run}");
        let made = crate::command_env::plain_command("git")
            .args(["worktree", "add", "-b", &branch])
            .arg(&path)
            .current_dir(project)
            .output()?;
        ensure!(made.status.success(), "worktree");
        Ok(serde_json::from_value(
            serde_json::json!({"path":path,"branch":branch}),
        )?)
    }
    fn start_harness(
        &self,
        _: ProviderKind,
        options: driver::DriverStartOptions,
        _: driver::WorkspaceContext,
        events: DriverEventSender,
    ) -> Result<driver::DriverHandle> {
        Ok(driver::DriverHandle::from_control(Arc::new(Worker {
            events,
            folder: options.cwd,
            seen: self.seen.clone(),
        })))
    }
}

#[test]
fn a_product_goes_from_task_to_review_into_the_project_and_waits_at_the_stage() {
    let directory = std::env::temp_dir().join(format!("ion-agency-run-{}", Uuid::new_v4()));
    let folder = directory.join("project");
    crate::delivery::create_project(&folder, "Trailhead").unwrap();
    let path = directory.join("control.db");
    let control = ControlStore::new(path.clone());
    let project = Uuid::new_v4();
    let store = Arc::new(StateStore::new(directory.join("tasks.db")));
    let mut state = store.load().unwrap();
    state.projects.push(Project {
        id: project,
        name: "Trailhead".into(),
        path: folder.clone(),
        created_at: unix_time(),
    });
    store.save(&mut state).unwrap();
    let plan = Blueprint::parse(
        r#"{"roles":[{"role":"lead","name":"Lead","expertise":"","instructions":"You lead."},
                     {"role":"maker","name":"Maker","reportsTo":"lead","expertise":"","instructions":"You make.","may":["write"]}],
            "tasks":[{"key":"a","stage":"idea","role":"maker","title":"Write the brief","detail":"notes.md"},
                     {"key":"b","stage":"idea","role":"maker","title":"Write the plan","detail":"notes.md","after":["a"]},
                     {"key":"c","stage":"design","role":"maker","title":"Draw it","detail":"notes.md"}]}"#,
    )
    .unwrap();
    control
        .start_agency(
            &AgencyStart {
                project_id: project,
                idea: "Maps".into(),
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
    let workers = Arc::new(Workers::default());
    let runtime = TeamRuntime::with_executor(
        Arc::new(TeamCoordinator::new(path)),
        store,
        Arc::new(Mutex::new(state)),
        Arc::new(DaemonSettingsStore::open(directory.join("settings.json")).unwrap()),
        Default::default(),
        workers.clone(),
    );
    *runtime.publisher.lock() = Some(RuntimePublisher::for_test());

    let deadline = Instant::now() + Duration::from_secs(60);
    let board = loop {
        runtime.poll_board().unwrap();
        runtime.poll_agencies().unwrap();
        let board = runtime.control.board(None, unix_time()).unwrap();
        if board.agencies[0].waiting {
            break board;
        }
        assert!(Instant::now() < deadline, "stalled: {board:#?}");
        thread::sleep(Duration::from_millis(20));
    };
    let states: Vec<_> = board.tasks.iter().map(|task| task.state).collect();
    assert_eq!(
        states,
        [BoardState::Done, BoardState::Done, BoardState::Backlog]
    );
    // Sent back once, then both results arrived in the project in order.
    let notes = std::fs::read_to_string(folder.join("notes.md")).unwrap();
    let lines: Vec<_> = notes.lines().collect();
    assert_eq!(lines.len(), 3, "{notes}");
    assert!(lines[0].contains("Write the brief") && lines[2].contains("Write the plan"));
    let seen = workers.seen.lock().clone();
    assert!(
        seen.iter()
            .any(|p| p.contains("say who it is for") && !p.contains("VERDICT: PASS"))
    );
    // The lead saw what was asked, what was said and which files changed.
    let review = seen.iter().find(|p| p.contains("VERDICT: PASS")).unwrap();
    for part in [
        "You lead.",
        "Write the brief",
        "I wrote notes.md",
        "?? notes.md",
    ] {
        assert!(review.contains(part), "{part} missing in {review}");
    }
    runtime.shutdown();
    let jobs: Vec<_> = runtime.board_jobs.lock().drain().collect();
    drop(jobs);
    drop(runtime);
    let _ = std::fs::remove_dir_all(&directory);
}
