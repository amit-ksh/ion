//! What the kept runs of one workflow say about it. Everything comes from the
//! stored runs and the usage ledger. What was not recorded stays unknown.
use super::*;
use waku_protocol::workflow_insights::*;

const REVIEW_MINIMUM: u32 = 5;
const MAX_INSTRUCTIONS: usize = 12_000;

struct Sample {
    run: AutomationRun,
    /// It ran with the steps and agents the workflow has now.
    current: bool,
}
/// The way of working: the steps and who does them. A run's name and goal may
/// differ every time, so they do not count as a change.
fn process(pinned: &Pinned) -> Result<String> {
    let mut records = pinned
        .definitions
        .records
        .iter()
        .map(serde_json::to_string)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    records.sort();
    Ok(serde_json::to_string(&(&pinned.workflow.stages, records))?)
}
/// Every finished attempt at a step, oldest first.
fn attempts(run: &AutomationRun) -> impl Iterator<Item = (usize, &AutomationStage)> {
    run.rounds
        .iter()
        .flat_map(|round| {
            round
                .stages
                .iter()
                .enumerate()
                .map(|(offset, stage)| (usize::from(round.first_stage) + offset, stage))
        })
        .chain(run.stages.iter().enumerate())
        .filter(|(_, stage)| !stage.skipped && (stage.completed || stage.outcome.is_some()))
}
fn failed(stage: &AutomationStage) -> bool {
    stage
        .outcome
        .as_ref()
        .is_some_and(|outcome| !outcome.passed)
}
fn finished_at(stage: &AutomationStage) -> Option<u64> {
    stage
        .outcome
        .as_ref()
        .map(|outcome| outcome.finished_at)
        .or(stage.finished_at)
}
fn seconds(stage: &AutomationStage) -> Option<u64> {
    Some(finished_at(stage)?.saturating_sub(stage.started_at?))
}
/// Tokens this attempt used, or `None` when its agent does not report them.
fn tokens(db: &Connection, stage: &AutomationStage) -> Result<Option<u64>> {
    let sum = |column: &str, id: Uuid| -> Result<Option<u64>> {
        // The user may carry the conversation on later; that is not this step.
        let until = finished_at(stage)
            .filter(|_| column == "task_id")
            .map_or(i64::MAX as u64, |at| at.saturating_add(5));
        Ok(db.query_row(
            &format!("SELECT sum(input_tokens+output_tokens) FROM ion_usage_ledger WHERE {column}=? AND observed_at<=?"),
            params![id.to_string(), until],
            |row| row.get(0),
        )?)
    };
    match &stage.action {
        StageAction::Check { .. } => Ok(Some(0)),
        StageAction::Team => sum("run_id", stage.team_run_id),
        StageAction::Agent { .. } => sum("task_id", stage.task_id),
        StageAction::Together { branches } => {
            let mut total = 0u64;
            for branch in 0..branches.len() {
                let Some(used) = sum("task_id", branch_task(stage.task_id, branch))? else {
                    return Ok(None);
                };
                total = total.saturating_add(used);
            }
            Ok(Some(total))
        }
    }
}
/// The middle value: one night spent waiting does not distort it.
fn typical(mut values: Vec<u64>) -> Option<u64> {
    values.sort_unstable();
    let middle = values.len() / 2;
    match values.len() {
        0 => None,
        count if count % 2 == 1 => Some(values[middle]),
        _ => Some(values[middle - 1].midpoint(values[middle])),
    }
}
/// The command a check stopped at, from the evidence it left.
fn failed_command(summary: &str) -> Option<&str> {
    let mut command = None;
    for line in summary.lines() {
        if let Some(typed) = line.strip_prefix("$ ") {
            command = Some(typed);
        } else if line.starts_with("failed (") || line.starts_with("timed out after ") {
            return command;
        }
    }
    None
}
/// Where each step of an earlier version is now. A renamed step starts over.
fn positions(run: &AutomationRun, workflow: &Workflow) -> Vec<Option<usize>> {
    let mut taken = vec![false; workflow.stages.len()];
    run.stages
        .iter()
        .map(|old| {
            let found = workflow
                .stages
                .iter()
                .enumerate()
                .position(|(index, now)| {
                    !taken[index] && now.title.trim().eq_ignore_ascii_case(old.title.trim())
                })?;
            taken[found] = true;
            Some(found)
        })
        .collect()
}

#[derive(Default)]
struct StepTally {
    step: StepInsights,
    seconds: Vec<u64>,
    tokens: Vec<u64>,
    commands: Vec<(String, u32)>,
}
fn summarize(
    db: &Connection,
    workflow: &Workflow,
    samples: &[&Sample],
) -> Result<WorkflowInsights> {
    let mut steps: Vec<StepTally> = workflow
        .stages
        .iter()
        .map(|stage| StepTally {
            step: StepInsights {
                title: stage.title.clone(),
                ..Default::default()
            },
            ..Default::default()
        })
        .collect();
    let mut insights = WorkflowInsights {
        workflow_id: workflow.id,
        runs: samples.len() as u32,
        ..Default::default()
    };
    let (mut lengths, mut waits, mut totals) = (Vec::new(), Vec::new(), Vec::new());
    for sample in samples {
        let run = &sample.run;
        match run.status {
            AutomationStatus::Completed => insights.completed += 1,
            AutomationStatus::Canceled => insights.stopped += 1,
            _ => insights.open += 1,
        }
        let places = positions(run, workflow);
        // Per step of this run: attempts, time and tokens; `None` once unknown.
        let mut spent: Vec<(u32, Option<u64>, Option<u64>)> =
            vec![(0, Some(0), Some(0)); steps.len()];
        let (mut working, mut used, mut end) = (Some(0u64), Some(0u64), None);
        for (index, stage) in attempts(run) {
            let took = seconds(stage);
            let cost = tokens(db, stage)?;
            working = working.zip(took).map(|(a, b)| a + b);
            used = used.zip(cost).map(|(a, b)| a.saturating_add(b));
            end = end.max(finished_at(stage));
            let Some(place) = places.get(index).copied().flatten() else {
                continue;
            };
            let tally = &mut steps[place];
            let (count, time, cost_so_far) = &mut spent[place];
            tally.step.attempts += 1;
            if failed(stage) {
                tally.step.failed += 1;
                tally.step.failed_first += u32::from(*count == 0);
                if let Some(command) = stage
                    .outcome
                    .as_ref()
                    .and_then(|outcome| failed_command(&outcome.summary))
                {
                    match tally
                        .commands
                        .iter_mut()
                        .find(|(known, _)| known == command)
                    {
                        Some((_, times)) => *times += 1,
                        None => tally.commands.push((command.to_owned(), 1)),
                    }
                }
            }
            *count += 1;
            *time = time.zip(took).map(|(a, b)| a + b);
            *cost_so_far = cost_so_far.zip(cost).map(|(a, b)| a.saturating_add(b));
        }
        for (tally, (count, time, cost)) in steps.iter_mut().zip(spent) {
            if count > 0 {
                tally.step.runs += 1;
                tally.seconds.extend(time);
                tally.tokens.extend(cost);
            }
        }
        if run.status == AutomationStatus::Completed {
            if let (Some(end), Some(working)) = (end, working) {
                let length = end.saturating_sub(run.created_at);
                lengths.push(length);
                waits.push(length.saturating_sub(working));
            }
            totals.extend(used);
        }
    }
    insights.seconds = typical(lengths);
    insights.waiting_seconds = typical(waits);
    insights.tokens = typical(totals);
    insights.steps = steps
        .into_iter()
        .map(|mut tally| {
            tally.step.seconds = typical(tally.seconds);
            tally.step.tokens = typical(tally.tokens);
            // The first of equals, so the answer does not change by itself.
            tally.step.failing_command = tally
                .commands
                .into_iter()
                .rev()
                .max_by_key(|(_, times)| *times)
                .map(|(command, _)| command);
            tally.step
        })
        .collect();
    Ok(insights)
}
/// Runs that finished without a failed step, among those that finished or
/// failed. A run stopped for another reason says nothing about the steps.
fn first_try<'a>(samples: impl Iterator<Item = &'a Sample>) -> Option<FirstTry> {
    let mut result = FirstTry::default();
    for Sample { run, .. } in samples {
        let failures = attempts(run).any(|(_, stage)| failed(stage));
        let completed = run.status == AutomationStatus::Completed;
        if completed || failures && run.status == AutomationStatus::Canceled {
            result.runs += 1;
            result.clean += u32::from(completed && !failures);
        }
    }
    (result.runs > 0).then_some(result)
}

/// The step that repairs what `index` finds: where its loop goes back to, or
/// the last agent before it.
fn repairer(workflow: &Workflow, index: usize) -> Option<(usize, Uuid)> {
    let agent = |at: usize| match workflow.stages.get(at)?.action {
        StageAction::Agent { agent_id } => Some((at, agent_id)),
        _ => None,
    };
    if let WorkflowTransition::OnResult {
        on_fail: WorkflowTarget::Stage { index: back },
        ..
    } = workflow.stages[index].transition
        && usize::from(back) < index
        && let Some(found) = agent(back.into())
    {
        return Some(found);
    }
    (0..index).rev().find_map(agent)
}
fn suggest(
    workflow: &Workflow,
    agents: &[&AgentProfile],
    steps: &[StepInsights],
    samples: &[&Sample],
) -> Option<WorkflowSuggestion> {
    let profile = |id: Uuid| agents.iter().find(|agent| agent.id == id).copied();
    let title = |index: usize| workflow.stages[index].title.trim();
    // A check that mostly fails at first costs a round every time.
    let costly = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| {
            step.runs >= INSIGHT_MINIMUM
                && step.failed_first * 2 >= step.runs
                && step.failing_command.is_some()
        })
        .max_by_key(|(index, step)| {
            (
                step.failed_first * 1000 / step.runs,
                std::cmp::Reverse(*index),
            )
        });
    if let Some((index, step)) = costly
        && let Some(command) = &step.failing_command
        && let Some((at, agent_id)) = repairer(workflow, index)
        && let Some(agent) = profile(agent_id)
    {
        let told = [&workflow.stages[at].instructions, &agent.instructions]
            .iter()
            .any(|text| text.to_lowercase().contains(&command.to_lowercase()));
        let written = format!(
            "{}\n\nBefore you finish, run `{command}` and fix what it reports.",
            workflow.stages[at].instructions.trim_end()
        );
        let (advice, instructions) = if told {
            (
                format!(
                    "\"{}\" is already told to run it and it still fails. Try another agent or model for that step.",
                    title(at)
                ),
                None,
            )
        } else if !agent.access.shell {
            (
                format!(
                    "{} may not run commands. Allow it, then have \"{}\" run this one before it finishes.",
                    agent.name,
                    title(at)
                ),
                None,
            )
        } else {
            (
                format!(
                    "Have \"{}\" run it before finishing, so the work comes back less often.",
                    title(at)
                ),
                Some(written.trim_start().to_owned()).filter(|text| text.len() <= MAX_INSTRUCTIONS),
            )
        };
        return Some(WorkflowSuggestion {
            reason: format!(
                "\"{}\" failed on the first try in {} of {} runs, most often at `{command}`.",
                step.title, step.failed_first, step.runs
            ),
            advice,
            step: at as u16,
            instructions,
        });
    }
    // Asking for another round again and again means the goal is too large.
    for (index, stage) in workflow.stages.iter().enumerate() {
        let used_up = samples
            .iter()
            .filter_map(|sample| sample.run.stages.get(index))
            .filter(|run| {
                run.gate == Some(StageGate::AnotherRound) || run.max_rounds > stage.max_rounds
            })
            .count();
        if used_up >= 2 && used_up * 3 >= samples.len() {
            let at = repairer(workflow, index).map_or(index, |(at, _)| at);
            return Some(WorkflowSuggestion {
                reason: format!(
                    "{used_up} of {} runs used up their rounds at \"{}\".",
                    samples.len(),
                    title(index)
                ),
                advice: format!(
                    "Give each run a smaller goal, or \"{}\" a stronger model.",
                    title(at)
                ),
                step: at as u16,
                instructions: None,
            });
        }
    }
    // A reviewer on the builder's own model shares its blind spots.
    for (index, stage) in workflow.stages.iter().enumerate() {
        let (StageAction::Agent { agent_id }, WorkflowTransition::OnResult { .. }) =
            (&stage.action, &stage.transition)
        else {
            continue;
        };
        if steps[index].runs < REVIEW_MINIMUM || steps[index].failed > 0 {
            continue;
        }
        let Some(((at, builder), reviewer)) = repairer(workflow, index)
            .and_then(|(at, id)| Some((at, profile(id)?)))
            .zip(profile(*agent_id))
        else {
            continue;
        };
        if (builder.provider, &builder.model) == (reviewer.provider, &reviewer.model) {
            return Some(WorkflowSuggestion {
                reason: format!(
                    "\"{}\" passed every time in {} runs, and it uses the same model as \"{}\".",
                    title(index),
                    steps[index].runs,
                    title(at)
                ),
                advice: "Give it to an agent on another model. It will notice different mistakes."
                    .into(),
                step: index as u16,
                instructions: None,
            });
        }
    }
    None
}

impl TeamCoordinator {
    /// How a workflow's recent runs went, including the ones a routine started.
    pub fn workflow_insights(&self, id: Uuid) -> Result<WorkflowInsights> {
        let mut db = self.connect()?;
        let tx = db.transaction()?;
        let definitions = crate::control::ControlStore::read(&tx)?;
        let workflow = definitions
            .records
            .iter()
            .find_map(|record| match record {
                ControlRecord::Workflow(workflow) if workflow.id == id => Some(workflow.clone()),
                _ => None,
            })
            .context("This workflow no longer exists")?;
        let sources: Vec<String> = std::iter::once(id)
            .chain(
                definitions
                    .records
                    .iter()
                    .filter_map(|record| match record {
                        ControlRecord::Routine(routine) if routine.workflow_id == Some(id) => {
                            Some(routine.id)
                        }
                        _ => None,
                    }),
            )
            .map(|id| id.to_string())
            .collect();
        // A draft that cannot run has no version to compare with.
        let now = pin(definitions, id).ok();
        let version = now.as_ref().map(process).transpose()?;
        let rows: Vec<(String, String)> = tx
            .prepare(&format!(
                "SELECT body,pinned FROM ion_automation_runs WHERE definition_id IN ({}) AND status!='\"skipped\"' ORDER BY json_extract(body,'$.createdAt') DESC,id DESC LIMIT {INSIGHT_RUNS}",
                vec!["?"; sources.len()].join(",")
            ))?
            .query_map(rusqlite::params_from_iter(&sources), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let samples = rows
            .into_iter()
            .map(|(body, pinned)| {
                let pinned: Pinned = serde_json::from_str(&pinned)?;
                Ok(Sample {
                    run: serde_json::from_str(&body)?,
                    current: Some(process(&pinned)?) == version,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let recent: Vec<&Sample> = samples.iter().filter(|sample| sample.current).collect();
        let changed = recent.len() < samples.len();
        // Too few runs since the change: show the older ones too, but never
        // advise on them, because the change may already be the answer.
        let enough = recent.len() >= INSIGHT_MINIMUM as usize;
        let shown = if enough {
            recent.clone()
        } else {
            samples.iter().collect()
        };
        let mut insights = summarize(&tx, &workflow, &shown)?;
        insights.since_change = enough && changed;
        if workflow.stages.iter().any(|stage| {
            matches!(stage.action, StageAction::Check { .. })
                || matches!(stage.transition, WorkflowTransition::OnResult { .. })
        }) {
            insights.now = first_try(recent.iter().copied());
            insights.before = first_try(samples.iter().filter(|sample| !sample.current));
        }
        if let Some(now) = now.filter(|_| enough) {
            let agents: Vec<&AgentProfile> = now
                .definitions
                .records
                .iter()
                .filter_map(|record| match record {
                    ControlRecord::Agent(agent) => Some(agent),
                    _ => None,
                })
                .collect();
            insights.suggestion = suggest(&workflow, &agents, &insights.steps, &recent);
        }
        tx.commit()?;
        Ok(insights)
    }
}
