use super::*;

struct Fixture {
    store: ControlStore,
    dir: PathBuf,
    project: Uuid,
    agent: Uuid,
}
impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("ion-board-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = Self {
            store: ControlStore::new(dir.join("state.sqlite3")),
            dir,
            project: Uuid::new_v4(),
            agent: Uuid::new_v4(),
        };
        fixture.add_agent(fixture.agent);
        fixture
    }
    fn add_agent(&self, id: Uuid) {
        self.store
            .connect()
            .unwrap()
            .execute(
                "INSERT INTO ion_control_records VALUES(?,'agent','{}')",
                [id.to_string()],
            )
            .unwrap();
    }
    fn edit(&self, title: &str) -> BoardTaskEdit {
        BoardTaskEdit {
            id: Uuid::new_v4(),
            project_id: self.project,
            goal_id: None,
            parent_id: None,
            title: title.into(),
            detail: String::new(),
            owner: Some(self.agent),
        }
    }
    fn ready(&self, title: &str, now: u64) -> BoardTask {
        self.store
            .save_board_task(&self.edit(title), None, true, now)
            .unwrap()
    }
    fn claim(&self, now: u64) -> Option<ClaimedTask> {
        self.store
            .claim_board_task(|_| Ok(1), &HashSet::new(), now)
            .unwrap()
    }
    fn get(&self, id: Uuid) -> BoardTask {
        find_task(&self.store.connect().unwrap(), id)
            .unwrap()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_task_is_claimed_once_however_many_workers_ask() {
    let f = Fixture::new();
    let task = f.ready("Fix login", 100);
    let claims: Vec<_> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8).map(|_| scope.spawn(|| f.claim(101))).collect();
        workers
            .into_iter()
            .filter_map(|worker| worker.join().unwrap())
            .collect()
    });
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].task.id, task.id);
    assert_eq!(f.get(task.id).state, BoardState::Working);
    assert!(f.claim(102).is_none());
}

#[test]
fn only_a_ready_task_starts_its_agent() {
    let f = Fixture::new();
    let edit = f.edit("Later");
    let task = f.store.save_board_task(&edit, None, false, 100).unwrap();
    assert_eq!(task.state, BoardState::Backlog);
    assert!(f.claim(101).is_none());
    let task = f
        .store
        .move_board_task(task.id, task.revision, BoardState::Ready, None, 102)
        .unwrap();
    assert_eq!(f.claim(103).unwrap().task.id, task.id);
    // Work with no agent waits for a person.
    let mut mine = f.edit("Mine");
    mine.owner = None;
    f.store.save_board_task(&mine, None, true, 104).unwrap();
    assert!(
        f.store
            .claim_board_task(|_| Ok(9), &HashSet::new(), 105)
            .unwrap()
            .is_none()
    );
}

#[test]
fn wake_ups_for_the_same_task_are_merged() {
    let f = Fixture::new();
    let task = f.ready("Once", 100);
    let db = f.store.connect().unwrap();
    for now in 101..105 {
        wake(&db, task.id, now).unwrap();
    }
    let claimed = f.claim(110).unwrap();
    // Two more arrive while it works: it runs once more, not twice.
    wake(&db, task.id, 111).unwrap();
    wake(&db, task.id, 112).unwrap();
    assert!(
        f.store
            .finish_board_task(task.id, claimed.claim, Ok("done"), 113)
            .unwrap()
    );
    assert_eq!(f.get(task.id).state, BoardState::Ready);
    let again = f.claim(114).unwrap();
    f.store
        .finish_board_task(task.id, again.claim, Ok("All tests pass"), 115)
        .unwrap();
    let task = f.get(task.id);
    assert_eq!(task.state, BoardState::Review);
    assert_eq!(task.note.as_deref(), Some("All tests pass"));
    assert!(f.claim(116).is_none());
}

#[test]
fn a_paused_or_busy_agent_starts_nothing_new() {
    let f = Fixture::new();
    let first = f.ready("First", 100);
    let second = f.ready("Second", 101);
    f.store.pause_agent(f.agent, true).unwrap();
    assert!(f.claim(102).is_none());
    f.store.pause_agent(f.agent, false).unwrap();
    assert_eq!(f.claim(103).unwrap().task.id, first.id);
    assert!(f.claim(104).is_none(), "the agent is already working");
    let parallel = f
        .store
        .claim_board_task(|_| Ok(2), &HashSet::new(), 105)
        .unwrap();
    assert_eq!(parallel.unwrap().task.id, second.id);
    assert!(f.store.pause_agent(Uuid::new_v4(), true).is_err());
}

#[test]
fn a_failure_or_a_restart_waits_for_a_person() {
    let f = Fixture::new();
    let task = f.ready("Risky", 100);
    let claimed = f.claim(101).unwrap();
    // An old worker cannot settle someone else's claim.
    assert!(
        !f.store
            .finish_board_task(task.id, Uuid::new_v4(), Ok("no"), 102)
            .unwrap()
    );
    f.store
        .finish_board_task(task.id, claimed.claim, Err("Claude signed out"), 103)
        .unwrap();
    let blocked = f.get(task.id);
    assert_eq!(blocked.state, BoardState::Blocked);
    assert_eq!(blocked.note.as_deref(), Some("Claude signed out"));
    assert!(f.claim(104).is_none());
    f.store
        .move_board_task(task.id, blocked.revision, BoardState::Ready, None, 105)
        .unwrap();
    f.claim(106).unwrap();
    assert_eq!(f.store.release_board_claims(107).unwrap(), 1);
    assert_eq!(f.get(task.id).state, BoardState::Blocked);
    assert!(f.claim(108).is_none());
}

#[test]
fn working_tasks_and_stale_edits_are_protected() {
    let f = Fixture::new();
    let edit = f.edit("Shared");
    let task = f.store.save_board_task(&edit, None, false, 100).unwrap();
    // A repeated create returns the task it already made.
    let again = f.store.save_board_task(&edit, None, false, 101).unwrap();
    assert_eq!((again.number, again.revision), (1, 1));
    let changed = f
        .store
        .save_board_task(&edit, Some(task.revision), true, 102)
        .unwrap();
    assert!(
        f.store
            .save_board_task(&edit, Some(task.revision), false, 103)
            .is_err()
    );
    f.claim(104).unwrap();
    let working = f.get(task.id);
    assert!(working.revision > changed.revision);
    let revision = Some(working.revision);
    assert!(
        f.store
            .save_board_task(&edit, revision, false, 105)
            .is_err()
    );
    assert!(
        f.store
            .move_board_task(task.id, working.revision, BoardState::Done, None, 105)
            .is_err()
    );
    assert!(
        f.store
            .remove_board_task(task.id, working.revision, 105)
            .is_err()
    );
}

#[test]
fn goals_and_subtasks_stay_inside_one_project_without_loops() {
    let f = Fixture::new();
    let goal = Goal {
        id: Uuid::new_v4(),
        project_id: f.project,
        title: "Ship 1.0".into(),
        detail: String::new(),
        done: false,
        created_at: 0,
    };
    f.store.save_goal(&goal, 100).unwrap();
    let mut parent = f.edit("Parent");
    parent.goal_id = Some(goal.id);
    let saved = f.store.save_board_task(&parent, None, false, 101).unwrap();
    let mut child = f.edit("Child");
    child.parent_id = Some(parent.id);
    f.store.save_board_task(&child, None, false, 102).unwrap();
    // A loop, another project's parent, and another project's goal.
    parent.parent_id = Some(child.id);
    let revision = Some(saved.revision);
    assert!(
        f.store
            .save_board_task(&parent, revision, false, 103)
            .is_err()
    );
    let mut foreign = f.edit("Foreign");
    foreign.project_id = Uuid::new_v4();
    foreign.parent_id = Some(child.id);
    assert!(f.store.save_board_task(&foreign, None, false, 104).is_err());
    foreign.parent_id = None;
    foreign.goal_id = Some(goal.id);
    assert!(f.store.save_board_task(&foreign, None, false, 105).is_err());
    // Removing either keeps the work.
    f.store.remove_goal(goal.id, 106).unwrap();
    let parent = f.get(parent.id);
    assert_eq!(parent.goal_id, None);
    f.store
        .remove_board_task(parent.id, parent.revision, 107)
        .unwrap();
    assert_eq!(f.get(child.id).parent_id, None);
    let board = f.store.board(Some(f.project), 108).unwrap();
    assert_eq!((board.goals.len(), board.tasks.len()), (0, 1));
}

#[test]
fn a_used_up_budget_stops_new_work_until_a_person_allows_more() {
    let f = Fixture::new();
    let now = 1_800_000_000;
    let budget = WorkBudget {
        runs: Some(1),
        ..Default::default()
    };
    f.store
        .save_work_budget(BudgetScope::Agent, f.agent, &budget)
        .unwrap();
    let first = f.ready("First", now);
    let claimed = f.claim(now).unwrap();
    let (run, thread) = (Uuid::new_v4(), Uuid::new_v4());
    f.store
        .begin_agent_run(run, f.agent, f.project, thread, now)
        .unwrap();
    f.store.end_agent_run(run, now + 90).unwrap();
    f.store
        .finish_board_task(first.id, claimed.claim, Ok("ok"), now + 90)
        .unwrap();
    let status = f.store.board(None, now + 91).unwrap().budgets.remove(0);
    assert_eq!((status.usage.runs, status.usage.minutes), (1, 2));
    // The harness reported nothing, so the tokens are unknown rather than zero.
    assert_eq!(status.usage.unknown_runs, 1);
    assert!(status.stops());
    let second = f.ready("Second", now + 92);
    assert!(f.claim(now + 93).is_none());
    let blocked = f.get(second.id);
    assert_eq!(blocked.state, BoardState::Blocked);
    assert!(blocked.note.unwrap().contains("budget"));
    f.store
        .override_work_budget(BudgetScope::Agent, f.agent, true, now + 94)
        .unwrap();
    f.store
        .move_board_task(
            second.id,
            blocked.revision,
            BoardState::Ready,
            None,
            now + 95,
        )
        .unwrap();
    assert_eq!(f.claim(now + 96).unwrap().task.id, second.id);
    // The next month starts from nothing, and so does the override.
    let later = now + 40 * 24 * 3600;
    let status = f.store.board(None, later).unwrap().budgets.remove(0);
    assert_eq!(status.usage.runs, 0);
    assert!(!status.overridden);
    f.store
        .save_work_budget(BudgetScope::Agent, f.agent, &WorkBudget::default())
        .unwrap();
    assert!(f.store.board(None, later).unwrap().budgets.is_empty());
}

#[test]
fn returned_work_carries_its_message_once() {
    let f = Fixture::new();
    let task = f.ready("Draft", 100);
    let claimed = f.claim(101).unwrap();
    assert_eq!(claimed.feedback, None);
    f.store
        .finish_board_task(task.id, claimed.claim, Ok("ready"), 102)
        .unwrap();
    let review = f.get(task.id);
    let send = |state, message| {
        f.store
            .move_board_task(task.id, f.get(task.id).revision, state, message, 103)
    };
    assert!(send(BoardState::Done, Some("nice")).is_err());
    assert_eq!(f.get(task.id).revision, review.revision);
    send(BoardState::Ready, Some(" Add a test ")).unwrap();
    let claimed = f.claim(104).unwrap();
    assert_eq!(claimed.feedback.as_deref(), Some("Add a test"));
    f.store
        .finish_board_task(task.id, claimed.claim, Err("stopped"), 105)
        .unwrap();
    send(BoardState::Ready, None).unwrap();
    assert_eq!(f.claim(106).unwrap().feedback, None);
}

#[test]
fn a_folder_without_git_has_one_agent_at_a_time_and_a_lost_agent_is_reported() {
    let f = Fixture::new();
    let task = f.ready("Edit in place", 100);
    let held = HashSet::from([f.project]);
    assert!(
        f.store
            .claim_board_task(|_| Ok(1), &held, 101)
            .unwrap()
            .is_none()
    );
    assert_eq!(f.get(task.id).state, BoardState::Ready);
    assert!(
        f.store
            .claim_board_task(|_| Err("Its agent was removed"), &HashSet::new(), 102)
            .unwrap()
            .is_none()
    );
    let task = f.get(task.id);
    assert_eq!(task.state, BoardState::Blocked);
    assert_eq!(task.note.as_deref(), Some("Its agent was removed"));
}

#[test]
fn reassigning_moves_open_work_but_not_the_task_in_progress() {
    let f = Fixture::new();
    let working = f.ready("Working", 100);
    f.claim(101).unwrap();
    let waiting = f.ready("Waiting", 102);
    let other = Uuid::new_v4();
    assert!(
        f.store
            .reassign_agent_tasks(f.agent, Some(other), 103)
            .is_err()
    );
    f.add_agent(other);
    let moved = f.store.reassign_agent_tasks(f.agent, Some(other), 104);
    assert_eq!(moved.unwrap(), 1);
    assert_eq!(f.get(working.id).owner, Some(f.agent));
    // The new owner is free, so it starts at once.
    let claimed = f.claim(105).unwrap();
    assert_eq!(
        (claimed.task.id, claimed.task.owner),
        (waiting.id, Some(other))
    );
}
