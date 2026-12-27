use super::*;

struct Case {
    agency: Agency,
    board: Vec<BoardTask>,
    lead: Uuid,
    worker: Uuid,
}
/// Three tasks: one, one after it, and one in the next stage.
fn case(autonomy: Autonomy) -> Case {
    let (lead, worker, project) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    let task = |index: usize, stage, after: Vec<Uuid>| AgencyTask {
        task_id: ids[index],
        stage,
        after,
        careful: false,
        plans: None,
        every_days: None,
        rounds: 0,
        review: None,
        done_at: None,
    };
    let board = ids
        .iter()
        .enumerate()
        .map(|(index, id)| BoardTask {
            id: *id,
            number: index as u32 + 1,
            project_id: project,
            goal_id: None,
            parent_id: None,
            title: format!("Task {index}"),
            detail: String::new(),
            state: BoardState::Backlog,
            owner: Some(worker),
            thread: None,
            note: None,
            revision: 1,
            created_at: 0,
            updated_at: 0,
        })
        .collect();
    Case {
        agency: Agency {
            project_id: project,
            idea: "A map that works offline".into(),
            autonomy,
            stage: Stage::Idea,
            waiting: false,
            paused: false,
            team_id: Uuid::new_v4(),
            crew: vec![
                CrewMember {
                    role: "director".into(),
                    agent_id: lead,
                    reports_to: None,
                },
                CrewMember {
                    role: "engineer".into(),
                    agent_id: worker,
                    reports_to: Some(lead),
                },
            ],
            tasks: vec![
                task(0, Stage::Idea, vec![]),
                task(1, Stage::Idea, vec![ids[0]]),
                task(2, Stage::Design, vec![]),
            ],
            started_at: 0,
        },
        board,
        lead,
        worker,
    }
}
impl Case {
    fn moves(&self, now: u64) -> Vec<Move> {
        self.agency.moves(&self.board, now)
    }
    fn id(&self, index: usize) -> Uuid {
        self.board[index].id
    }
}

#[test]
fn the_shipped_agency_covers_every_stage_and_asks_before_anything_public() {
    let plan = Blueprint::shipped();
    for stage in Stage::ALL {
        assert!(
            plan.tasks.iter().any(|task| task.stage == stage),
            "{stage:?}"
        );
    }
    // One head, and everyone else answers to someone who can review them.
    let heads: Vec<_> = plan
        .roles
        .iter()
        .filter(|r| r.reports_to.is_none())
        .collect();
    assert_eq!(heads.len(), 1);
    assert_eq!(heads[0].role, "director");
    for task in &plan.tasks {
        // Posts are only drafted by agents; a person publishes each of them.
        assert_eq!(task.careful, task.key == "online", "{}", task.title);
    }
    // What repeats is only what keeps a live product going.
    assert!(
        plan.tasks
            .iter()
            .filter(|task| task.every_days.is_some())
            .all(|task| task.stage >= Stage::Grow)
    );
}

#[test]
fn a_plan_with_a_loose_end_is_refused_with_the_reason() {
    let mut plan = Blueprint::shipped();
    plan.tasks[1].after = vec!["announce".into()];
    assert!(plan.check().unwrap_err().contains("waits for “announce”"));
    let mut plan = Blueprint::shipped();
    plan.roles[0].reports_to = Some("writer".into());
    assert!(plan.check().unwrap_err().contains("reports to “writer”"));
    let mut plan = Blueprint::shipped();
    plan.tasks[0].role = "poet".into();
    assert!(plan.check().unwrap_err().contains("needs a role “poet”"));
    assert!(
        Blueprint::parse("{}")
            .unwrap_err()
            .contains("not an agency file")
    );
}

#[test]
fn work_moves_from_task_to_lead_to_the_next_stage() {
    let mut case = case(Autonomy::EveryStage);
    assert_eq!(case.moves(1), [Move::Start(case.id(0))]);
    case.board[0].state = BoardState::Working;
    assert!(case.moves(1).is_empty());
    case.board[0].state = BoardState::Review;
    assert_eq!(case.moves(1), [Move::Review(case.id(0))]);
    assert_eq!(case.agency.lead_of(case.worker), Some(case.lead));
    // Being reviewed already: nobody starts a second review.
    case.agency.tasks[0].review = Some(Uuid::new_v4());
    assert!(case.moves(1).is_empty());
    case.agency.tasks[0].review = None;
    case.board[0].state = BoardState::Done;
    assert_eq!(case.moves(1), [Move::Start(case.id(1))]);
    case.board[1].state = BoardState::Canceled;
    assert_eq!(case.agency.progress(Stage::Idea, &case.board), (2, 2));
    assert_eq!(case.moves(1), [Move::CloseStage]);
    case.agency.waiting = true;
    assert!(case.moves(1).is_empty(), "a person opens the next stage");
    (case.agency.waiting, case.agency.stage) = (false, Stage::Design);
    assert_eq!(case.moves(1), [Move::Start(case.id(2))]);
    case.agency.paused = true;
    assert!(case.moves(1).is_empty());
}

#[test]
fn people_who_want_to_check_everything_do_and_careful_tasks_always_ask() {
    let mut every = case(Autonomy::EveryTask);
    every.board[0].state = BoardState::Review;
    assert!(every.moves(1).is_empty());

    // Nobody is above the head. A person looks, unless they wanted otherwise.
    let mut head = case(Autonomy::EveryStage);
    head.board[0].owner = Some(head.lead);
    head.board[0].state = BoardState::Review;
    assert!(head.moves(1).is_empty());
    head.agency.autonomy = Autonomy::OnlyCareful;
    assert_eq!(head.moves(1), [Move::Review(head.id(0))]);

    let mut careful = case(Autonomy::OnlyCareful);
    careful.agency.tasks[0].careful = true;
    assert!(careful.moves(1).is_empty());
    assert_eq!(careful.agency.asks(&careful.board), [careful.id(0)]);
    careful.board[0].state = BoardState::Review;
    assert!(
        careful.moves(1).is_empty(),
        "its result is for a person too"
    );
    assert!(careful.agency.asks(&careful.board).is_empty());
}

#[test]
fn repeating_work_comes_back_only_once_the_product_is_live() {
    let mut case = case(Autonomy::EveryStage);
    case.agency.tasks[2].every_days = Some(7);
    case.agency.tasks[2].done_at = Some(1_000);
    for task in &mut case.board {
        task.state = BoardState::Done;
    }
    let due = 1_000 + 7 * DAY;
    case.agency.stage = Stage::Grow;
    case.agency.waiting = true;
    assert!(case.moves(due).is_empty());
    case.agency.stage = Stage::Care;
    assert!(case.moves(due - 1).is_empty());
    assert_eq!(case.moves(due), [Move::Repeat(case.id(2))]);
}

#[test]
fn a_plan_is_read_from_the_end_of_an_answer_and_cannot_wait_for_itself() {
    let answer = "Here is the plan.\n```ion-tasks\n[\
        {\"title\":\"Save maps\",\"role\":\"engineer\",\"detail\":\"Store tiles\",\"after\":[\"Save maps\",\"Show size\"]},\
        {\"title\":\"Show size\",\"role\":\"engineer\",\"after\":[\"Save maps\",\"Nothing\"]},\
        {\"title\":\"Sing\",\"role\":\"poet\"}]\n```\nDone.";
    let tasks = planned(answer, &["engineer"]).unwrap();
    assert_eq!(tasks.len(), 2);
    assert!(tasks[0].after.is_empty());
    assert_eq!(tasks[1].after, ["Save maps"]);
    assert_eq!(planned("No list here", &["engineer"]), None);
    assert_eq!(planned("```ion-tasks\nnot json\n```", &["engineer"]), None);
}
