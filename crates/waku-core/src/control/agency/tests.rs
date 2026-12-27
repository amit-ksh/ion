use super::*;
use waku_protocol::model::ProviderKind;

struct Fixture {
    store: ControlStore,
    dir: PathBuf,
    project: Uuid,
}
impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("ion-agency-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self {
            store: ControlStore::new(dir.join("state.sqlite3")),
            dir,
            project: Uuid::new_v4(),
        }
    }
    fn request(&self, project: Uuid, from: Stage) -> AgencyStart {
        AgencyStart {
            project_id: project,
            idea: "Trail maps that work without a signal".into(),
            from,
            autonomy: Autonomy::EveryStage,
            harnesses: [ProviderKind::Claude, ProviderKind::Codex]
                .map(|provider| AgencyHarness {
                    provider,
                    account_id: None,
                    model: Some("works-here".into()),
                })
                .to_vec(),
        }
    }
    fn start(&self, from: Stage) -> Agency {
        self.store
            .start_agency(&self.request(self.project, from), &Blueprint::shipped(), 10)
            .unwrap()
    }
    fn agency(&self) -> Agency {
        load(&self.store.connect().unwrap(), self.project).unwrap()
    }
    fn tasks(&self) -> Vec<BoardTask> {
        self.store.board(Some(self.project), 10).unwrap().tasks
    }
    fn task(&self, title: &str) -> BoardTask {
        self.tasks()
            .into_iter()
            .find(|task| task.title == title)
            .unwrap_or_else(|| panic!("no task {title}"))
    }
    fn set(&self, id: Uuid, state: BoardState) {
        set_state(&self.store.connect().unwrap(), id, state, 11).unwrap();
    }
    fn advance(&self) -> Vec<ReviewJob> {
        self.store.advance_agencies(4, 12).unwrap().1
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn starting_sets_up_the_crew_the_plan_and_nothing_twice() {
    let f = Fixture::new();
    let agency = f.start(Stage::Idea);
    let records = f.store.load().unwrap().records;
    let agent = |role: &str| {
        let id = agency
            .crew
            .iter()
            .find(|m| m.role == role)
            .unwrap()
            .agent_id;
        records
            .iter()
            .find_map(|record| match record {
                ControlRecord::Agent(agent) if agent.id == id => Some(agent.clone()),
                _ => None,
            })
            .unwrap()
    };
    // Judgement gets the strongest model, checks another harness.
    assert_eq!(agent("director").model.as_deref(), Some("opus"));
    assert_eq!(agent("writer").model.as_deref(), Some("haiku"));
    assert_eq!(agent("tester").provider, ProviderKind::Codex);
    assert_eq!(agent("tester").model.as_deref(), Some("works-here"));
    let team = records
        .iter()
        .find_map(|record| match record {
            ControlRecord::Team(team) if team.id == agency.team_id => Some(team),
            _ => None,
        })
        .unwrap();
    assert_eq!(team.members.len(), agency.crew.len());
    assert!(
        f.tasks()
            .iter()
            .all(|t| t.state == BoardState::Backlog && t.owner.is_some())
    );

    let again = f.store.start_agency(
        &f.request(f.project, Stage::Idea),
        &Blueprint::shipped(),
        20,
    );
    assert!(again.unwrap_err().to_string().contains("already"));
    // Another product gets the same people, and only the stages it needs.
    let second = Uuid::new_v4();
    let second = f
        .store
        .start_agency(&f.request(second, Stage::Launch), &Blueprint::shipped(), 20)
        .unwrap();
    assert_eq!(second.crew, agency.crew);
    assert_eq!(second.team_id, agency.team_id);
    assert_eq!(f.store.load().unwrap().records.len(), records.len());
    assert!(second.tasks.iter().all(|task| task.stage >= Stage::Launch));
}

#[test]
fn a_lead_sends_work_back_twice_and_then_asks_a_person() {
    let f = Fixture::new();
    f.start(Stage::Idea);
    assert!(f.advance().is_empty());
    let brief = f.task("Understand the idea and who it is for");
    assert_eq!(brief.state, BoardState::Ready);
    assert_eq!(
        f.task("Work out how it earns money").state,
        BoardState::Backlog
    );
    for round in 1..=MAX_ROUNDS + 1 {
        f.set(brief.id, BoardState::Review);
        let jobs = f.advance();
        assert_eq!(jobs.len(), 1);
        assert!(f.advance().is_empty(), "one review at a time");
        f.store
            .finish_review(&jobs[0], Verdict::Fail("Name the competitors"), 13)
            .unwrap();
        let expected = if round <= MAX_ROUNDS {
            BoardState::Ready
        } else {
            BoardState::Blocked
        };
        assert_eq!(f.task(&brief.title).state, expected, "round {round}");
    }
    assert!(
        f.task(&brief.title)
            .note
            .unwrap()
            .contains("Name the competitors")
    );
}

#[test]
fn a_decision_made_by_a_person_during_a_review_counts() {
    let f = Fixture::new();
    f.start(Stage::Idea);
    f.advance();
    let brief = f.task("Understand the idea and who it is for");
    f.set(brief.id, BoardState::Review);
    let job = f.advance().remove(0);
    f.store.accept_agency_task(brief.id, "", 13).unwrap();
    f.store
        .finish_review(&job, Verdict::Fail("Again please"), 14)
        .unwrap();
    assert_eq!(f.task(&brief.title).state, BoardState::Done);
}

#[test]
fn the_plan_fills_the_build_stage_and_a_person_opens_it() {
    let f = Fixture::new();
    f.start(Stage::Idea);
    for title in [
        "Understand the idea and who it is for",
        "Work out how it earns money",
    ] {
        f.store
            .accept_agency_task(f.task(title).id, "", 13)
            .unwrap();
    }
    f.advance();
    let plan = f.task("Decide on the first version");
    assert_eq!(plan.state, BoardState::Ready);
    assert!(plan.detail.contains("ion-tasks") && plan.detail.contains("engineer"));
    let answer = "```ion-tasks\n[{\"title\":\"Save maps\",\"role\":\"engineer\",\"detail\":\"Tiles\"},{\"title\":\"Show size\",\"role\":\"engineer\",\"after\":[\"Save maps\"]}]\n```";
    f.store.accept_agency_task(plan.id, answer, 14).unwrap();
    let build: Vec<_> = f
        .agency()
        .tasks
        .iter()
        .filter(|task| task.stage == Stage::Build)
        .map(|task| task.task_id)
        .collect();
    assert_eq!(build, [f.task("Save maps").id, f.task("Show size").id]);
    assert!(
        !f.tasks()
            .iter()
            .any(|task| task.title == "Build the first version")
    );

    f.advance();
    assert!(f.agency().waiting);
    assert!(f.advance().is_empty());
    f.store.open_next_stage(f.project).unwrap();
    assert!(f.store.open_next_stage(f.project).is_err());
    f.advance();
    assert_eq!(f.agency().stage, Stage::Design);
    assert_eq!(
        f.task("Give it a name, a look and a voice").state,
        BoardState::Ready
    );
    assert_eq!(f.task("Save maps").state, BoardState::Backlog);
}

#[test]
fn a_careful_task_waits_for_a_yes_every_time_it_comes_back() {
    let f = Fixture::new();
    f.start(Stage::Care);
    f.store
        .change_agency(f.project, |tx, agency| {
            let id = add_task(
                tx,
                agency,
                Stage::Care,
                "writer",
                "Publish",
                "",
                10,
                |task| {
                    task.careful = true;
                    task.every_days = Some(7);
                },
            )?;
            Ok(id)
        })
        .unwrap();
    f.advance();
    let publish = f.task("Publish");
    assert_eq!(publish.state, BoardState::Backlog);
    assert_eq!(f.agency().asks(&f.tasks()), [publish.id]);
    f.store
        .connect()
        .unwrap()
        .execute(
            "UPDATE ion_board_tasks SET thread=? WHERE id=?",
            [Uuid::new_v4().to_string(), publish.id.to_string()],
        )
        .unwrap();
    f.store.accept_agency_task(publish.id, "", 100).unwrap();
    assert!(f.task("Publish").thread.is_some(), "done work can be read");
    f.store.advance_agencies(4, 100 + 8 * 24 * 60 * 60).unwrap();
    assert_eq!(f.task("Publish").state, BoardState::Backlog);
    // Last week's copy and conversation know an older project.
    assert_eq!(f.task("Publish").thread, None);
    // The weekly work without a public side starts by itself.
    assert_eq!(f.task("Read what users say").state, BoardState::Ready);
}
