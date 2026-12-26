use super::*;
use crate::usage_ledger::NativeSoloReceipt;
use waku_protocol::workflow_insights::*;

const LINT: &str = "npm run lint";

fn command(typed: &str) -> StageCommand {
    StageCommand {
        argv: typed.split(' ').map(str::to_owned).collect(),
        timeout_seconds: 60,
    }
}
/// Build, check and review. A failed check or review goes back to the build.
fn feature(f: &Fixture, builder: Uuid, reviewer: Uuid) -> Workflow {
    let back = |on_pass| WorkflowTransition::OnResult {
        on_pass,
        on_fail: WorkflowTarget::Stage { index: 0 },
    };
    Workflow {
        id: Uuid::new_v4(),
        name: "Feature".into(),
        project_id: f.project,
        prompt: "Make it work".into(),
        limits: None,
        stages: vec![
            WorkflowStage {
                title: "Build".into(),
                instructions: "Build the change".into(),
                action: StageAction::Agent { agent_id: builder },
                ..Default::default()
            },
            WorkflowStage {
                title: "Check".into(),
                action: StageAction::Check {
                    commands: vec![command(LINT), command("npm test")],
                },
                max_rounds: Some(3),
                transition: back(WorkflowTarget::Stage { index: 2 }),
                ..Default::default()
            },
            WorkflowStage {
                title: "Review".into(),
                instructions: "Review the change".into(),
                action: StageAction::Agent { agent_id: reviewer },
                max_rounds: Some(3),
                transition: back(WorkflowTarget::Finish),
                ..Default::default()
            },
        ],
    }
}
/// The user allows commands; everything else may start by itself.
fn allow(f: &Fixture, w: &Workflow) {
    let rev = f.definitions.load().unwrap().revision;
    let run = f
        .store
        .start_automation(Uuid::new_v4(), w.id, rev, 10)
        .unwrap();
    tick(f, 10);
    settle(f, true, "Built", 11, None);
    tick(f, 12);
    let run = f.store.automation_run(run.id).unwrap();
    assert_eq!(run.stages[1].gate, Some(StageGate::Commands));
    let run = f
        .store
        .resolve_automation_gate(run.id, run.revision, 1, true, 12)
        .unwrap();
    f.store.stop_automation(run.id, run.revision, 12).unwrap();
}
/// End the step that is working now.
fn settle(f: &Fixture, passed: bool, summary: &str, now: u64, used: Option<(u64, u64)>) -> Uuid {
    let stage = f.store.owned_stages().unwrap().remove(0);
    if let Some((input_tokens, output_tokens)) = used {
        f.definitions
            .record_native_solo_usage(
                &NativeSoloReceipt {
                    source_id: Uuid::new_v4(),
                    project_id: f.project,
                    task_id: stage.task,
                    provider: ProviderKind::Codex,
                    model: None,
                    usage: ModelTokenUsage {
                        input_tokens,
                        output_tokens,
                    },
                },
                now,
            )
            .unwrap();
    }
    assert!(f.store.finish_stage(&stage, passed, summary, now).unwrap());
    stage.task
}
fn lint_failed() -> String {
    format!("$ {LINT}\nfailed (exit code: 1) after 4s\nsrc/map.ts: unused import\n")
}
const CHECKED: &str = "$ npm run lint\npassed in 4s\n$ npm test\npassed in 9s\n";

/// A run where the check fails `failures` times before it passes.
fn run(f: &Fixture, w: &Workflow, start: u64, failures: usize) -> Uuid {
    let rev = f.definitions.load().unwrap().revision;
    let id = f
        .store
        .start_automation(Uuid::new_v4(), w.id, rev, start)
        .unwrap()
        .id;
    let mut now = start;
    tick(f, now);
    for round in 0..=failures {
        now += 60;
        settle(f, true, "Built", now, Some((900, 100)));
        tick(f, now);
        now += 10;
        let passed = round == failures;
        settle(
            f,
            passed,
            &if passed {
                CHECKED.into()
            } else {
                lint_failed()
            },
            now,
            None,
        );
        tick(f, now);
    }
    now += 30;
    settle(f, true, "VERDICT: PASS", now, Some((400, 100)));
    tick(f, now);
    assert_eq!(
        f.store.automation_run(id).unwrap().status,
        AutomationStatus::Completed
    );
    id
}
fn give_shell(f: &Fixture, id: Uuid) {
    let agent = f
        .definitions
        .load()
        .unwrap()
        .records
        .into_iter()
        .find_map(|r| match r {
            ControlRecord::Agent(agent) if agent.id == id => Some(agent),
            _ => None,
        });
    let mut agent = agent.unwrap();
    agent.access.shell = true;
    save(f, ControlRecord::Agent(agent));
}

#[test]
fn a_check_that_keeps_failing_first_suggests_one_edit_and_measures_whether_it_helped() {
    let f = Fixture::new();
    give_shell(&f, f.agents[1]);
    let mut w = feature(&f, f.agents[1], f.agents[2]);
    save(&f, ControlRecord::Workflow(w.clone()));
    allow(&f, &w);
    run(&f, &w, 1_000, 1);
    run(&f, &w, 2_000, 2);
    let early = f.store.workflow_insights(w.id).unwrap();
    // The stopped first run counts, but two that reached the check are too few.
    assert_eq!((early.runs, early.completed, early.stopped), (3, 2, 1));
    assert_eq!(early.suggestion, None);

    run(&f, &w, 3_000, 0);
    let insights = f.store.workflow_insights(w.id).unwrap();
    assert_eq!((insights.runs, insights.open), (4, 0));
    assert!(!insights.since_change);
    assert_eq!(insights.before, None);
    assert_eq!(insights.now, Some(FirstTry { clean: 1, runs: 3 }));
    let [build, check, review] = &insights.steps[..] else {
        panic!("three steps")
    };
    assert_eq!((build.runs, build.attempts, build.failed), (4, 7, 0));
    assert_eq!((check.runs, check.attempts), (3, 6));
    assert_eq!((check.failed, check.failed_first), (3, 2));
    assert_eq!(check.failing_command.as_deref(), Some(LINT));
    // Two rounds of ten seconds in the middle run; commands use no tokens.
    assert_eq!((check.seconds, check.tokens), (Some(20), Some(0)));
    assert_eq!((review.seconds, review.tokens), (Some(30), Some(500)));
    // 60+10 per round and a 30 second review: 100, 170 and 240.
    assert_eq!(insights.seconds, Some(170));
    assert_eq!(insights.waiting_seconds, Some(0));
    assert_eq!(insights.tokens, Some(2_500));

    let suggestion = insights.suggestion.unwrap();
    assert_eq!(suggestion.step, 0);
    assert!(
        suggestion.reason.contains("2 of 3 runs"),
        "{}",
        suggestion.reason
    );
    let instructions = suggestion.instructions.unwrap();
    assert!(instructions.starts_with("Build the change\n\n"));
    assert!(instructions.contains("`npm run lint`"));

    // Taking the advice starts the numbers over, and it is not repeated.
    w.stages[0].instructions = instructions;
    save(&f, ControlRecord::Workflow(w.clone()));
    let changed = f.store.workflow_insights(w.id).unwrap();
    assert_eq!(changed.suggestion, None);
    assert_eq!((changed.runs, changed.since_change), (4, false));
    assert_eq!(changed.before, Some(FirstTry { clean: 1, runs: 3 }));
    assert_eq!(changed.now, None);
    for start in [4_000, 5_000, 6_000] {
        run(&f, &w, start, 0);
    }
    let better = f.store.workflow_insights(w.id).unwrap();
    assert_eq!((better.runs, better.since_change), (3, true));
    assert_eq!(better.now, Some(FirstTry { clean: 3, runs: 3 }));
    assert_eq!(better.steps[1].failed, 0);
    assert_eq!(better.suggestion, None);

    // Still failing after being told: more of the same advice would not help.
    for start in [7_000, 8_000, 9_000, 10_000] {
        run(&f, &w, start, 1);
    }
    let told = f.store.workflow_insights(w.id).unwrap().suggestion.unwrap();
    assert!(told.advice.contains("already told"), "{}", told.advice);
    assert_eq!(told.instructions, None);
}

#[test]
fn an_edit_is_only_offered_to_an_agent_that_may_run_commands() {
    let f = Fixture::new();
    let w = feature(&f, f.agents[1], f.agents[2]);
    save(&f, ControlRecord::Workflow(w.clone()));
    allow(&f, &w);
    for start in [1_000, 2_000, 3_000] {
        run(&f, &w, start, 1);
    }
    let suggestion = f.store.workflow_insights(w.id).unwrap().suggestion.unwrap();
    assert!(suggestion.advice.contains("may not run commands"));
    assert_eq!(suggestion.instructions, None);
}

#[test]
fn waiting_for_the_user_and_missing_usage_are_told_apart_from_work() {
    let f = Fixture::new();
    let mut w = feature(&f, f.agents[1], f.agents[2]);
    w.stages.truncate(1);
    w.stages[0].requires_decision = true;
    save(&f, ControlRecord::Workflow(w.clone()));
    let id = start(&f, w.clone()).id;
    tick(&f, 100);
    let asked = f.store.automation_run(id).unwrap();
    f.store
        .resolve_automation_gate(id, asked.revision, 0, true, 700)
        .unwrap();
    tick(&f, 700);
    settle(&f, true, "Done", 760, None);
    tick(&f, 760);
    let insights = f.store.workflow_insights(w.id).unwrap();
    assert_eq!(insights.completed, 1);
    assert_eq!(
        (insights.seconds, insights.waiting_seconds),
        (Some(660), Some(600))
    );
    assert_eq!(insights.steps[0].seconds, Some(60));
    // This agent reported nothing, which is not the same as nothing used.
    assert_eq!((insights.steps[0].tokens, insights.tokens), (None, None));
    // Nothing here can fail, so there is no first try to speak of.
    assert_eq!((insights.now, insights.before), (None, None));
}

#[test]
fn running_a_failed_step_again_keeps_the_failure_in_the_history() {
    let f = Fixture::new();
    let mut w = feature(&f, f.agents[1], f.agents[2]);
    // No loop: a failed check asks what to do.
    w.stages.truncate(2);
    w.stages[1].transition = WorkflowTransition::Next;
    w.stages[1].max_rounds = None;
    save(&f, ControlRecord::Workflow(w.clone()));
    allow(&f, &w);
    let rev = f.definitions.load().unwrap().revision;
    let id = f
        .store
        .start_automation(Uuid::new_v4(), w.id, rev, 1_000)
        .unwrap()
        .id;
    tick(&f, 1_000);
    settle(&f, true, "Built", 1_010, None);
    tick(&f, 1_010);
    settle(&f, false, &lint_failed(), 1_020, None);
    tick(&f, 1_020);
    let asked = f.store.automation_run(id).unwrap();
    assert_eq!(asked.stages[1].gate, Some(StageGate::RunAgain));
    f.store
        .resolve_automation_gate(id, asked.revision, 1, true, 1_030)
        .unwrap();
    tick(&f, 1_030);
    settle(&f, true, CHECKED, 1_040, None);
    tick(&f, 1_040);
    let done = f.store.automation_run(id).unwrap();
    assert_eq!(done.status, AutomationStatus::Completed);
    assert_eq!(done.rounds.len(), 1);
    assert_eq!(done.rounds[0].first_stage, 1);
    let check = f.store.workflow_insights(w.id).unwrap().steps.remove(1);
    assert_eq!(
        (check.attempts, check.failed, check.failed_first),
        (2, 1, 1)
    );
}

#[test]
fn a_reviewer_on_the_builders_model_that_never_objects_is_worth_changing() {
    let f = Fixture::new();
    let mut w = feature(&f, f.agents[1], f.agents[1]);
    w.stages.remove(1);
    w.stages[1].transition = WorkflowTransition::OnResult {
        on_pass: WorkflowTarget::Finish,
        on_fail: WorkflowTarget::Stage { index: 0 },
    };
    save(&f, ControlRecord::Workflow(w.clone()));
    for start in 1..=5u64 {
        let start = start * 1_000;
        let rev = f.definitions.load().unwrap().revision;
        f.store
            .start_automation(Uuid::new_v4(), w.id, rev, start)
            .unwrap();
        tick(&f, start);
        settle(&f, true, "Built", start + 10, None);
        tick(&f, start + 10);
        settle(&f, true, "VERDICT: PASS", start + 20, None);
        tick(&f, start + 20);
    }
    let suggestion = f.store.workflow_insights(w.id).unwrap().suggestion.unwrap();
    assert_eq!(suggestion.step, 1);
    assert!(
        suggestion.reason.contains("same model"),
        "{}",
        suggestion.reason
    );
    // Renaming a step starts its numbers again and never borrows another's.
    w.stages[1].title = "Second look".into();
    save(&f, ControlRecord::Workflow(w.clone()));
    let renamed = f.store.workflow_insights(w.id).unwrap();
    assert_eq!((renamed.steps[0].runs, renamed.steps[1].runs), (5, 0));
}

#[test]
fn agents_side_by_side_are_found_again_and_their_tokens_add_up() {
    let task = Uuid::new_v4();
    assert_eq!(branch_task(task, 0), branch_task(task, 0));
    assert_ne!(branch_task(task, 0), branch_task(task, 1));
    let f = Fixture::new();
    let mut w = feature(&f, f.agents[1], f.agents[2]);
    w.stages.truncate(1);
    let part = |agent_id| StageBranch {
        agent_id,
        instructions: "Your half".into(),
    };
    w.stages[0].action = StageAction::Together {
        branches: vec![part(f.agents[1]), part(f.agents[2])],
    };
    save(&f, ControlRecord::Workflow(w.clone()));
    start(&f, w.clone());
    tick(&f, 100);
    let stage = f.store.owned_stages().unwrap().remove(0);
    for (index, tokens) in [(0, 300), (1, 700)] {
        f.definitions
            .record_native_solo_usage(
                &NativeSoloReceipt {
                    source_id: Uuid::new_v4(),
                    project_id: f.project,
                    task_id: branch_task(stage.task, index),
                    provider: ProviderKind::Codex,
                    model: None,
                    usage: ModelTokenUsage {
                        input_tokens: tokens,
                        output_tokens: 0,
                    },
                },
                110,
            )
            .unwrap();
    }
    assert!(f.store.finish_stage(&stage, true, "Joined", 120).unwrap());
    tick(&f, 120);
    let insights = f.store.workflow_insights(w.id).unwrap();
    assert_eq!(insights.steps[0].tokens, Some(1_000));
}
