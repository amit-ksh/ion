//! What is saved about each agency, and the steps that need nothing but the
//! database: handing out work whose turn has come, closing stages, and taking
//! a lead's verdict. Every change is one transaction with the board, so a
//! task never starts twice and no verdict is lost.
use super::board::{agent_exists, block, find_task, set_state};
use super::*;
use rusqlite::TransactionBehavior;
use waku_protocol::agency::*;
use waku_protocol::board::*;
use waku_protocol::teams::AgentAccess;
use waku_protocol::workflow_files::Grant;

/// The same crew may serve several products, one piece of work each.
const PARALLEL: u16 = 2;

pub(crate) fn schema(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS ion_agencies (project_id TEXT PRIMARY KEY,body TEXT NOT NULL);",
    )?;
    Ok(())
}
pub(crate) fn load_all(db: &Connection) -> Result<Vec<Agency>> {
    db.prepare("SELECT body FROM ion_agencies ORDER BY rowid")?
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|body| Ok(serde_json::from_str(&body?)?))
        .collect()
}
fn load(db: &Connection, project: Uuid) -> Result<Agency> {
    let body: Option<String> = db
        .query_row(
            "SELECT body FROM ion_agencies WHERE project_id=?",
            [project.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(serde_json::from_str(
        &body.context("This project has no agency yet")?,
    )?)
}
fn store(db: &Connection, agency: &Agency) -> Result<()> {
    db.execute(
        "INSERT INTO ion_agencies VALUES(?,?) ON CONFLICT(project_id) DO UPDATE SET body=excluded.body",
        params![agency.project_id.to_string(), serde_json::to_string(agency)?],
    )?;
    Ok(())
}
fn tasks_of(db: &Connection, agency: &Agency) -> Result<Vec<BoardTask>> {
    Ok(agency
        .tasks
        .iter()
        .map(|task| find_task(db, task.task_id))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect())
}

/// The model a new agent starts with. Claude's names stay the same between
/// releases, so its agents differ by role. Others get the one that was found
/// for this account.
fn model(harness: &AgencyHarness, strength: Strength) -> Option<String> {
    if harness.provider != waku_protocol::model::ProviderKind::Claude {
        return harness.model.clone();
    }
    let name = match strength {
        Strength::Strong => "opus",
        Strength::Balanced => "sonnet",
        Strength::Fast => "haiku",
    };
    Some(name.to_owned())
}
/// Roles that look for mistakes get the second harness when there is one:
/// a model misses its own mistakes more often than another's.
fn harness_for<'a>(role: &str, harnesses: &'a [AgencyHarness]) -> &'a AgencyHarness {
    let second = matches!(role, "tester" | "security");
    harnesses.get(usize::from(second)).unwrap_or(&harnesses[0])
}
fn agent(role: &RolePlan, harnesses: &[AgencyHarness]) -> AgentProfile {
    let harness = harness_for(&role.role, harnesses);
    AgentProfile {
        id: Uuid::new_v4(),
        name: role.name.clone(),
        expertise: role.expertise.clone(),
        instructions: role.instructions.clone(),
        provider: harness.provider,
        account_id: harness.account_id,
        model: model(harness, role.strength),
        expected_output: role.result.clone(),
        execution: Default::default(),
        access: AgentAccess {
            workspace_read: true,
            workspace_write: role.may.contains(&Grant::Write),
            shell: role.may.contains(&Grant::Commands),
            network: role.may.contains(&Grant::Network),
            app_actions: Vec::new(),
        },
        max_parallel_tasks: PARALLEL,
    }
}
/// Said with every task, through the goal it belongs to.
fn stage_detail(idea: &str, stage: Stage) -> String {
    format!(
        "This stage is over when: {}.\n\nThe product, in its owner's words:\n{}\n\nWhat others found out or decided is in the {NOTES_FOLDER}/ folder. Files are the only thing that is passed on, so write down what the next person needs.",
        stage.outcome(),
        idea.trim()
    )
}

/// Work for a lead: who reviews which task in which conversation.
#[derive(Clone, Debug)]
pub(crate) struct ReviewJob {
    pub task: BoardTask,
    /// `None` for the head of the agency, whose work passes by itself.
    pub lead: Option<Uuid>,
    pub thread: Uuid,
}
pub(crate) enum Verdict<'a> {
    /// Goes back with what has to change.
    Fail(&'a str),
    /// Only a person can go on from here.
    Unclear(&'a str),
}

impl ControlStore {
    /// Set up the crew and the whole plan. Nothing starts before the next
    /// poll. Agents of an earlier product are used again.
    pub(crate) fn start_agency(
        &self,
        start: &AgencyStart,
        plan: &Blueprint,
        now: u64,
    ) -> Result<Agency> {
        let idea = start.idea.trim();
        ensure!(
            !idea.is_empty() && idea.chars().count() <= MAX_IDEA,
            "Describe the product in at most {MAX_IDEA} characters"
        );
        ensure!(
            !start.harnesses.is_empty(),
            "Set up at least one agent, such as Claude Code or Codex, first"
        );
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let earlier = load_all(&tx)?;
        ensure!(
            !earlier
                .iter()
                .any(|agency| agency.project_id == start.project_id),
            "An agency already works on this project"
        );
        let mut snapshot = Self::read(&tx)?;
        let mut added: Vec<ControlRecord> = Vec::new();
        let mut crew: Vec<CrewMember> = Vec::new();
        for role in &plan.roles {
            let known = earlier
                .iter()
                .rev()
                .flat_map(|agency| &agency.crew)
                .filter(|member| member.role == role.role)
                .map(|member| member.agent_id)
                .find(|id| {
                    snapshot
                        .records
                        .iter()
                        .any(|record| matches!(record, ControlRecord::Agent(a) if a.id == *id))
                });
            let agent_id = known.unwrap_or_else(|| {
                let agent = agent(role, &start.harnesses);
                let id = agent.id;
                added.push(ControlRecord::Agent(agent));
                id
            });
            let reports_to = role.reports_to.as_ref().and_then(|lead| {
                crew.iter()
                    .find(|member| member.role == *lead)
                    .map(|member| member.agent_id)
            });
            crew.push(CrewMember {
                role: role.role.clone(),
                agent_id,
                reports_to,
            });
        }
        // The hierarchy is an ordinary team too, so it can be seen and changed
        // under Teams. A crew that is used again already has one.
        let team_id = earlier
            .iter()
            .rev()
            .find(|agency| {
                agency.crew == crew && snapshot.records.iter().any(|r| r.id() == agency.team_id)
            })
            .map_or_else(Uuid::new_v4, |agency| agency.team_id);
        if !snapshot.records.iter().any(|r| r.id() == team_id) {
            added.push(ControlRecord::Team(Team {
                id: team_id,
                name: "Agency".into(),
                objective: "Take a product from an idea to launch, and look after it.".into(),
                limits: None,
                members: crew
                    .iter()
                    .map(|member| TeamMember {
                        agent_id: member.agent_id,
                        parent_id: member.reports_to,
                    })
                    .collect(),
            }));
        }
        snapshot.records.extend(added.iter().cloned());
        validate(&snapshot)?;
        for record in &added {
            tx.execute(
                "INSERT INTO ion_control_records VALUES(?,?,?)",
                params![
                    record.id().to_string(),
                    record.kind(),
                    serde_json::to_string(record)?
                ],
            )?;
        }
        if !added.is_empty() {
            tx.execute(
                "UPDATE ion_control_revision SET revision=revision+1 WHERE id=1",
                [],
            )?;
        }

        let mut agency = Agency {
            project_id: start.project_id,
            idea: idea.to_owned(),
            autonomy: start.autonomy,
            stage: start.from,
            waiting: false,
            paused: false,
            team_id,
            crew,
            tasks: Vec::new(),
            started_at: now,
        };
        let mut ids: HashMap<&str, Uuid> = HashMap::new();
        for task in plan.tasks.iter().filter(|task| task.stage >= start.from) {
            let id = Uuid::new_v4();
            ids.insert(&task.key, id);
            let after = task
                .after
                .iter()
                .filter_map(|key| ids.get(key.as_str()).copied())
                .collect();
            let mut detail = task.detail.clone();
            if task.plans.is_some() {
                let roles: Vec<_> = plan.roles.iter().map(|role| role.role.as_str()).collect();
                let others: Vec<_> = plan
                    .tasks
                    .iter()
                    .filter(|other| other.key != task.key && Some(other.stage) != task.plans)
                    .map(|other| other.title.as_str())
                    .collect();
                detail += &format!(
                    " {}",
                    PLAN_FORMAT
                        .replace("ROLES", &roles.join(", "))
                        .replace("OTHERS", &others.join("; "))
                );
            }
            add_task(
                &tx,
                &mut agency,
                task.stage,
                &task.role,
                &task.title,
                &detail,
                now,
                |saved| {
                    saved.task_id = id;
                    saved.after = after;
                    saved.careful = task.careful;
                    saved.plans = task.plans;
                    saved.every_days = task.every_days;
                },
            )?;
        }
        store(&tx, &agency)?;
        tx.commit()?;
        Ok(agency)
    }

    pub(crate) fn agency_of_task(&self, task: Uuid) -> Result<Option<Agency>> {
        Ok(load_all(&self.connect()?)?
            .into_iter()
            .find(|agency| agency.task(task).is_some()))
    }

    fn change_agency<R>(
        &self,
        project: Uuid,
        change: impl FnOnce(&Connection, &mut Agency) -> Result<R>,
    ) -> Result<R> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut agency = load(&tx, project)?;
        let result = change(&tx, &mut agency)?;
        store(&tx, &agency)?;
        tx.commit()?;
        Ok(result)
    }
    pub fn pause_agency(&self, project: Uuid, paused: bool) -> Result<()> {
        self.change_agency(project, |_, agency| {
            agency.paused = paused;
            Ok(())
        })
    }
    pub fn set_agency_autonomy(&self, project: Uuid, autonomy: Autonomy) -> Result<()> {
        self.change_agency(project, |_, agency| {
            agency.autonomy = autonomy;
            Ok(())
        })
    }
    /// A person opens the next stage.
    pub fn open_next_stage(&self, project: Uuid) -> Result<()> {
        self.change_agency(project, |_, agency| {
            ensure!(agency.waiting, "This stage still has open work");
            agency.stage = agency.stage.next().context("This is the last stage")?;
            agency.waiting = false;
            Ok(())
        })
    }
    /// Its agents and tasks stay; only the plan that moves them ends.
    pub fn end_agency(&self, project: Uuid) -> Result<()> {
        self.connect()?.execute(
            "DELETE FROM ion_agencies WHERE project_id=?",
            [project.to_string()],
        )?;
        Ok(())
    }

    /// Reviews that were running when the daemon stopped start over.
    pub(crate) fn release_reviews(&self) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for mut agency in load_all(&tx)? {
            if agency.tasks.iter().any(|task| task.review.is_some()) {
                for task in &mut agency.tasks {
                    task.review = None;
                }
                store(&tx, &agency)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Hand out everything whose turn has come. Returns whether the board
    /// changed, and at most `room` reviews for the caller to run.
    pub(crate) fn advance_agencies(&self, room: usize, now: u64) -> Result<(bool, Vec<ReviewJob>)> {
        let mut db = self.connect()?;
        // Most of the time there is nothing to do; look without a write lock.
        let due = load_all(&db)?.into_iter().any(|agency| {
            tasks_of(&db, &agency).is_ok_and(|board| {
                agency
                    .moves(&board, now)
                    .iter()
                    .any(|step| room > 0 || !matches!(step, Move::Review(_)))
            })
        });
        if !due {
            return Ok((false, Vec::new()));
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut reviews: Vec<ReviewJob> = Vec::new();
        for mut agency in load_all(&tx)? {
            let board = tasks_of(&tx, &agency)?;
            for step in agency.moves(&board, now) {
                match step {
                    Move::Start(id) => set_state(&tx, id, BoardState::Ready, now)?,
                    Move::Repeat(id) => {
                        let careful = agency.task(id).is_some_and(|task| task.careful);
                        // A new conversation in a new copy: the old one ends
                        // where the project was back then.
                        tx.execute(
                            "UPDATE ion_board_tasks SET thread=NULL,feedback='It is time to do this again. Look at what changed since the last time first, and keep earlier results.',note=NULL WHERE id=?",
                            [id.to_string()],
                        )?;
                        let state = if careful {
                            BoardState::Backlog
                        } else {
                            BoardState::Ready
                        };
                        set_state(&tx, id, state, now)?;
                    }
                    Move::Review(id) if reviews.len() < room => {
                        let Some(task) = board.iter().find(|task| task.id == id).cloned() else {
                            continue;
                        };
                        let lead = task.owner.and_then(|owner| agency.lead_of(owner));
                        if let Some(lead) = lead
                            && !agent_exists(&tx, lead)?
                        {
                            block(
                                &tx,
                                id,
                                "Its lead was removed. Look at the result yourself",
                                now,
                            )?;
                            continue;
                        }
                        let thread = Uuid::new_v4();
                        if let Some(saved) = agency.tasks.iter_mut().find(|t| t.task_id == id) {
                            saved.review = Some(thread);
                        }
                        reviews.push(ReviewJob { task, lead, thread });
                    }
                    Move::Review(_) => {}
                    Move::CloseStage => match agency.autonomy {
                        Autonomy::OnlyCareful => {
                            agency.stage = agency.stage.next().unwrap_or(agency.stage);
                        }
                        Autonomy::EveryTask | Autonomy::EveryStage => agency.waiting = true,
                    },
                }
            }
            store(&tx, &agency)?;
        }
        tx.commit()?;
        Ok((true, reviews))
    }

    /// Accept a result: the task is done, and the tasks it planned are added.
    pub(crate) fn accept_agency_task(&self, task: Uuid, answer: &str, now: u64) -> Result<()> {
        let agency = self
            .agency_of_task(task)?
            .context("No agency works on this task")?;
        self.change_agency(agency.project_id, |tx, agency| {
            let saved = find_task(tx, task)?.context("This task was removed")?;
            ensure!(
                saved.state != BoardState::Working,
                "Stop the agent before you accept its work"
            );
            set_state(tx, task, BoardState::Done, now)?;
            let Some(entry) = agency.tasks.iter_mut().find(|entry| entry.task_id == task) else {
                return Ok(());
            };
            entry.review = None;
            entry.rounds = 0;
            entry.done_at = Some(now);
            let Some(stage) = entry.plans else {
                return Ok(());
            };
            let roles: Vec<String> = agency.crew.iter().map(|m| m.role.clone()).collect();
            let roles: Vec<&str> = roles.iter().map(String::as_str).collect();
            let Some(planned) = planned(answer, &roles) else {
                // The stage keeps the task that came with it.
                return Ok(());
            };
            if stage > agency.stage {
                replace_stage_tasks(tx, agency, stage, now)?;
            }
            let mut ids: HashMap<String, Uuid> = HashMap::new();
            for plan in planned {
                let after = plan
                    .after
                    .iter()
                    .filter_map(|title| ids.get(title).copied())
                    .collect();
                let id = add_task(
                    tx,
                    agency,
                    stage,
                    &plan.role,
                    &plan.title,
                    &plan.detail,
                    now,
                    |saved| saved.after = after,
                )?;
                ids.insert(plan.title, id);
            }
            Ok(())
        })
    }

    /// Take a lead's answer about a task that is still under review. A pass
    /// goes through [`Self::accept_agency_task`], once the work has arrived.
    pub(crate) fn finish_review(
        &self,
        job: &ReviewJob,
        verdict: Verdict<'_>,
        now: u64,
    ) -> Result<()> {
        self.change_agency(job.task.project_id, |tx, agency| {
            let id = job.task.id;
            let Some(entry) = agency
                .tasks
                .iter_mut()
                .find(|entry| entry.task_id == id && entry.review == Some(job.thread))
            else {
                return Ok(());
            };
            entry.review = None;
            // A person may have decided meanwhile; theirs counts.
            if find_task(tx, id)?.is_none_or(|task| task.state != BoardState::Review) {
                return Ok(());
            }
            match verdict {
                Verdict::Fail(feedback) if entry.rounds < MAX_ROUNDS => {
                    entry.rounds += 1;
                    tx.execute(
                        "UPDATE ion_board_tasks SET feedback=? WHERE id=?",
                        params![bounded(feedback), id.to_string()],
                    )?;
                    set_state(tx, id, BoardState::Ready, now)?;
                }
                Verdict::Fail(feedback) => {
                    entry.rounds = 0;
                    let note = format!(
                        "Its lead sent this back {MAX_ROUNDS} times and is still not satisfied. Decide what happens next.\n\n{feedback}"
                    );
                    block(tx, id, &bounded(&note), now)?;
                }
                Verdict::Unclear(reason) => block(tx, id, &bounded(reason), now)?,
            }
            Ok(())
        })
    }
}

fn bounded(text: &str) -> String {
    text.trim().chars().take(MAX_BOARD_DETAIL).collect()
}

/// A plan takes the place of what the stage came with. Work that has begun,
/// repeats or needs a person's yes stays.
fn replace_stage_tasks(db: &Connection, agency: &mut Agency, stage: Stage, now: u64) -> Result<()> {
    let mut replaced = Vec::new();
    for task in &agency.tasks {
        if task.stage == stage
            && !task.careful
            && task.every_days.is_none()
            && find_task(db, task.task_id)?.is_some_and(|task| task.state == BoardState::Backlog)
        {
            set_state(db, task.task_id, BoardState::Canceled, now)?;
            replaced.push(task.task_id);
        }
    }
    agency
        .tasks
        .retain(|task| !replaced.contains(&task.task_id));
    db.execute(
        "DELETE FROM ion_board_tasks WHERE state='canceled' AND thread IS NULL AND id IN (SELECT value FROM json_each(?))",
        [serde_json::to_string(&replaced)?],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn add_task(
    db: &Connection,
    agency: &mut Agency,
    stage: Stage,
    role: &str,
    title: &str,
    detail: &str,
    now: u64,
    change: impl FnOnce(&mut AgencyTask),
) -> Result<Uuid> {
    let owner = agency
        .crew
        .iter()
        .find(|member| member.role == role)
        .map(|member| member.agent_id);
    let mut entry = AgencyTask {
        task_id: Uuid::new_v4(),
        stage,
        after: Vec::new(),
        careful: false,
        plans: None,
        every_days: None,
        rounds: 0,
        review: None,
        done_at: None,
    };
    change(&mut entry);
    let goal = stage_goal(db, agency, stage, now)?;
    let number: u32 = db.query_row(
        "SELECT COALESCE(max(number),0)+1 FROM ion_board_tasks WHERE project_id=?",
        [agency.project_id.to_string()],
        |row| row.get(0),
    )?;
    let title: String = title.trim().chars().take(MAX_BOARD_TITLE).collect();
    db.execute(
        "INSERT INTO ion_board_tasks VALUES(?,?,?,?,NULL,?,?,'backlog',?,NULL,NULL,NULL,NULL,1,?,?)",
        params![
            entry.task_id.to_string(),
            number,
            agency.project_id.to_string(),
            goal.to_string(),
            title,
            bounded(detail),
            owner.map(|id| id.to_string()),
            now,
            now
        ],
    )?;
    let id = entry.task_id;
    agency.tasks.push(entry);
    Ok(id)
}
/// Each stage is a goal on the board, made when its first task is.
fn stage_goal(db: &Connection, agency: &Agency, stage: Stage, now: u64) -> Result<Uuid> {
    let known: Option<String> = db
        .query_row(
            "SELECT id FROM ion_goals WHERE project_id=? AND title=? AND created_at>=? ORDER BY created_at DESC LIMIT 1",
            params![agency.project_id.to_string(), stage.label(), agency.started_at],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = known {
        return Ok(id.parse()?);
    }
    let id = Uuid::new_v4();
    db.execute(
        "INSERT INTO ion_goals VALUES(?,?,?,?,0,?)",
        params![
            id.to_string(),
            agency.project_id.to_string(),
            stage.label(),
            stage_detail(&agency.idea, stage),
            now
        ],
    )?;
    Ok(id)
}

#[cfg(test)]
mod tests;
