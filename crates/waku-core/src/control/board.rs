//! Goals, tasks, agent wake-ups and budgets. Every change is one transaction,
//! so a task is claimed once however many wake-ups or clients ask for it.
use super::*;
use rusqlite::TransactionBehavior;
use std::collections::BTreeSet;
use waku_protocol::board::*;

const MAX_GOALS: u32 = 500;
const MAX_TASKS: u32 = 10_000;
const MAX_NOTE: usize = 4_000;

pub(crate) fn schema(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS ion_goals (
            id TEXT PRIMARY KEY,project_id TEXT NOT NULL,title TEXT NOT NULL,detail TEXT NOT NULL,
            done INTEGER NOT NULL,created_at INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS ion_goals_project ON ion_goals(project_id);
        CREATE TABLE IF NOT EXISTS ion_board_tasks (
            id TEXT PRIMARY KEY,number INTEGER NOT NULL,project_id TEXT NOT NULL,goal_id TEXT,parent_id TEXT,
            title TEXT NOT NULL,detail TEXT NOT NULL,state TEXT NOT NULL,owner TEXT,thread TEXT,note TEXT,
            feedback TEXT,claim TEXT,revision INTEGER NOT NULL,created_at INTEGER NOT NULL,updated_at INTEGER NOT NULL,
            UNIQUE(project_id,number));
        CREATE INDEX IF NOT EXISTS ion_board_state ON ion_board_tasks(state,owner);
        CREATE INDEX IF NOT EXISTS ion_board_parent ON ion_board_tasks(parent_id);
        CREATE INDEX IF NOT EXISTS ion_board_thread ON ion_board_tasks(thread);
        CREATE TABLE IF NOT EXISTS ion_agent_wakes (
            task_id TEXT PRIMARY KEY,created_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS ion_paused_agents (agent_id TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS ion_errands (thread TEXT PRIMARY KEY,body TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS ion_agent_runs (
            id TEXT PRIMARY KEY,agent_id TEXT NOT NULL,project_id TEXT NOT NULL,thread TEXT NOT NULL,
            started_at INTEGER NOT NULL,ended_at INTEGER);
        CREATE INDEX IF NOT EXISTS ion_agent_runs_agent ON ion_agent_runs(agent_id,started_at);
        CREATE INDEX IF NOT EXISTS ion_agent_runs_project ON ion_agent_runs(project_id,started_at);
        CREATE TABLE IF NOT EXISTS ion_work_budgets (
            scope TEXT NOT NULL,id TEXT NOT NULL,body TEXT NOT NULL,override_month INTEGER,
            PRIMARY KEY(scope,id));",
    )?;
    Ok(())
}

/// Work one agent has just taken, with everything its first message needs.
#[derive(Clone, Debug)]
pub(crate) struct ClaimedTask {
    pub task: BoardTask,
    pub claim: Uuid,
    pub goal: Option<Goal>,
    pub parent: Option<BoardTask>,
    /// What a person asked for when sending the task back.
    pub feedback: Option<String>,
}

fn tag(value: impl serde::Serialize) -> Result<String> {
    Ok(serde_json::to_value(value)?
        .as_str()
        .context("Invalid board value")?
        .to_owned())
}
fn untag<T: serde::de::DeserializeOwned>(value: String) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(value)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })
}
fn id(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<Uuid> {
    untag(row.get(index)?)
}
fn optional_id(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<Option<Uuid>> {
    row.get::<_, Option<String>>(index)?.map(untag).transpose()
}
const GOAL: &str = "id,project_id,title,detail,done,created_at";
fn goal(row: &rusqlite::Row<'_>) -> rusqlite::Result<Goal> {
    Ok(Goal {
        id: id(row, 0)?,
        project_id: id(row, 1)?,
        title: row.get(2)?,
        detail: row.get(3)?,
        done: row.get(4)?,
        created_at: row.get(5)?,
    })
}
const TASK: &str = "id,number,project_id,goal_id,parent_id,title,detail,state,owner,thread,note,revision,created_at,updated_at";
fn task(row: &rusqlite::Row<'_>) -> rusqlite::Result<BoardTask> {
    Ok(BoardTask {
        id: id(row, 0)?,
        number: row.get(1)?,
        project_id: id(row, 2)?,
        goal_id: optional_id(row, 3)?,
        parent_id: optional_id(row, 4)?,
        title: row.get(5)?,
        detail: row.get(6)?,
        state: untag(row.get(7)?)?,
        owner: optional_id(row, 8)?,
        thread: optional_id(row, 9)?,
        note: row.get(10)?,
        revision: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
    })
}
pub(super) fn find_task(db: &Connection, id: Uuid) -> Result<Option<BoardTask>> {
    Ok(db
        .query_row(
            &format!("SELECT {TASK} FROM ion_board_tasks WHERE id=?"),
            [id.to_string()],
            task,
        )
        .optional()?)
}
fn current(db: &Connection, id: Uuid, revision: u64) -> Result<BoardTask> {
    let task = find_task(db, id)?.context("This task was removed")?;
    ensure!(
        task.revision == revision,
        "This task changed while you were editing it. Check the latest version and try again"
    );
    Ok(task)
}
fn find_goal(db: &Connection, id: Uuid) -> Result<Option<Goal>> {
    Ok(db
        .query_row(
            &format!("SELECT {GOAL} FROM ion_goals WHERE id=?"),
            [id.to_string()],
            goal,
        )
        .optional()?)
}
fn check_text(title: &str, detail: &str) -> Result<()> {
    ensure!(
        !title.trim().is_empty()
            && title.chars().count() <= MAX_BOARD_TITLE
            && !title.chars().any(char::is_control),
        "Give it a title of at most {MAX_BOARD_TITLE} characters"
    );
    ensure!(
        detail.chars().count() <= MAX_BOARD_DETAIL,
        "Keep the description below {MAX_BOARD_DETAIL} characters"
    );
    Ok(())
}
/// Same project, no loop, and not too deep.
fn check_parent(db: &Connection, edit: &BoardTaskEdit) -> Result<()> {
    let mut next = edit.parent_id;
    let mut depth = 0;
    while let Some(id) = next {
        ensure!(id != edit.id, "A task cannot be its own subtask");
        depth += 1;
        ensure!(
            depth <= MAX_BOARD_DEPTH,
            "Subtasks can be at most {MAX_BOARD_DEPTH} levels deep"
        );
        let parent = find_task(db, id)?.context("The parent task was removed")?;
        ensure!(
            parent.project_id == edit.project_id,
            "A subtask belongs to the same project as its parent"
        );
        next = parent.parent_id;
    }
    Ok(())
}
pub(super) fn agent_exists(db: &Connection, id: Uuid) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM ion_control_records WHERE id=? AND kind='agent')",
        [id.to_string()],
        |row| row.get(0),
    )?)
}
/// One waiting wake-up per task, however often it is asked for.
fn wake(db: &Connection, task: Uuid, now: u64) -> Result<()> {
    db.execute(
        "INSERT INTO ion_agent_wakes VALUES(?,?) ON CONFLICT(task_id) DO NOTHING",
        params![task.to_string(), now],
    )?;
    Ok(())
}
fn unwake(db: &Connection, task: Uuid) -> Result<()> {
    db.execute(
        "DELETE FROM ion_agent_wakes WHERE task_id=?",
        [task.to_string()],
    )?;
    Ok(())
}

/// The calendar month `now` falls in, as a sortable number and its first second.
fn month(now: u64) -> (i64, u64) {
    use chrono::{Datelike, Local, TimeZone};
    let date = Local
        .timestamp_opt(now as i64, 0)
        .single()
        .unwrap_or_else(Local::now);
    let start = Local
        .with_ymd_and_hms(date.year(), date.month(), 1, 0, 0, 0)
        .earliest()
        .map_or(0, |start| start.timestamp().max(0) as u64);
    (
        i64::from(date.year()) * 12 + i64::from(date.month0()),
        start,
    )
}
fn usage(db: &Connection, scope: BudgetScope, id: Uuid, now: u64) -> Result<WorkUsage> {
    let since = month(now).1;
    // An agent's tokens are the calls in its own conversations plus its team work.
    let (column, owned) = match scope {
        BudgetScope::Agent => (
            "agent_id",
            "(agent_id=?1 OR task_id IN (SELECT thread FROM ion_agent_runs WHERE agent_id=?1))",
        ),
        BudgetScope::Project => ("project_id", "project_id=?1"),
    };
    let id = id.to_string();
    let tokens = db.query_row(
        &format!("SELECT COALESCE(sum(COALESCE(input_tokens,0)+COALESCE(output_tokens,0)),0) FROM ion_usage_ledger WHERE {owned} AND observed_at>=?2"),
        params![id, since],
        |row| row.get(0),
    )?;
    let (runs, seconds, unknown_runs) = db.query_row(
        &format!(
            "SELECT count(*),COALESCE(sum(COALESCE(ended_at,?3)-started_at),0),
             COALESCE(sum(ended_at IS NOT NULL AND NOT EXISTS(SELECT 1 FROM ion_usage_ledger u WHERE u.task_id=r.thread
               AND u.observed_at BETWEEN r.started_at AND r.ended_at AND u.input_tokens IS NOT NULL)),0)
             FROM ion_agent_runs r WHERE r.{column}=?1 AND r.started_at>=?2"
        ),
        params![id, since, now],
        |row| Ok((row.get(0)?, row.get::<_, u64>(1)?, row.get(2)?)),
    )?;
    Ok(WorkUsage {
        tokens,
        unknown_runs,
        minutes: seconds.div_ceil(60),
        runs,
    })
}
fn budgets(db: &Connection, now: u64) -> Result<Vec<WorkBudgetStatus>> {
    let this_month = month(now).0;
    let rows: Vec<(String, String, String, Option<i64>)> = db
        .prepare("SELECT scope,id,body,override_month FROM ion_work_budgets ORDER BY scope,id")?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .map(|(scope, id, body, override_month)| {
            let (scope, id) = (untag(scope)?, untag(id)?);
            Ok(WorkBudgetStatus {
                scope,
                id,
                budget: serde_json::from_str(&body)?,
                usage: usage(db, scope, id, now)?,
                overridden: override_month == Some(this_month),
            })
        })
        .collect()
}

impl ControlStore {
    pub fn board(&self, project: Option<Uuid>, now: u64) -> Result<Board> {
        let mut db = self.connect()?;
        let db = db.transaction()?;
        let project = project.map(|id| id.to_string());
        Ok(Board {
            goals: db
                .prepare(&format!("SELECT {GOAL} FROM ion_goals WHERE ?1 IS NULL OR project_id=?1 ORDER BY done,created_at,id"))?
                .query_map([&project], goal)?
                .collect::<rusqlite::Result<_>>()?,
            // Settled work stays reachable without making every load grow for ever.
            tasks: db
                .prepare(&format!(
                    "SELECT {TASK} FROM ion_board_tasks WHERE (?1 IS NULL OR project_id=?1) AND (state NOT IN ('done','canceled')
                     OR id IN (SELECT id FROM ion_board_tasks WHERE state IN ('done','canceled') AND (?1 IS NULL OR project_id=?1) ORDER BY updated_at DESC LIMIT 200))
                     ORDER BY project_id,number"
                ))?
                .query_map([&project], task)?
                .collect::<rusqlite::Result<_>>()?,
            paused_agents: db
                .prepare("SELECT agent_id FROM ion_paused_agents ORDER BY agent_id")?
                .query_map([], |row| id(row, 0))?
                .collect::<rusqlite::Result<_>>()?,
            budgets: budgets(&db, now)?,
            agencies: super::agency::load_all(&db)?
                .into_iter()
                .filter(|agency| project.as_ref().is_none_or(|id| agency.project_id.to_string() == *id))
                .collect(),
        })
    }

    pub fn save_goal(&self, value: &Goal, now: u64) -> Result<()> {
        ensure!(!value.id.is_nil(), "Choose an ID for this goal");
        check_text(&value.title, &value.detail)?;
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match find_goal(&tx, value.id)? {
            Some(saved) => ensure!(
                saved.project_id == value.project_id,
                "A goal stays in its project"
            ),
            None => ensure!(
                tx.query_row("SELECT count(*) FROM ion_goals", [], |row| row
                    .get::<_, u32>(0))?
                    < MAX_GOALS,
                "Remove a goal before adding another"
            ),
        }
        tx.execute(
            "INSERT INTO ion_goals VALUES(?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET title=excluded.title,detail=excluded.detail,done=excluded.done",
            params![value.id.to_string(), value.project_id.to_string(), value.title.trim(), value.detail, value.done, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Its tasks stay on the board without a goal.
    pub fn remove_goal(&self, id: Uuid, now: u64) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("UPDATE ion_board_tasks SET goal_id=NULL,revision=revision+1,updated_at=? WHERE goal_id=?", params![now, id.to_string()])?;
        tx.execute("DELETE FROM ion_goals WHERE id=?", [id.to_string()])?;
        tx.commit()?;
        Ok(())
    }

    /// Create a task, or change one that nobody is working on. `start` also
    /// hands it to its owner.
    pub fn save_board_task(
        &self,
        edit: &BoardTaskEdit,
        revision: Option<u64>,
        start: bool,
        now: u64,
    ) -> Result<BoardTask> {
        ensure!(!edit.id.is_nil(), "Choose an ID for this task");
        check_text(&edit.title, &edit.detail)?;
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_parent(&tx, edit)?;
        if let Some(goal) = edit.goal_id {
            ensure!(
                find_goal(&tx, goal)?.is_some_and(|goal| goal.project_id == edit.project_id),
                "Choose a goal in the same project"
            );
        }
        if let Some(owner) = edit.owner {
            ensure!(
                agent_exists(&tx, owner)?,
                "This agent was removed. Choose another owner"
            );
        }
        let saved = match revision {
            Some(revision) => Some(current(&tx, edit.id, revision)?),
            None => {
                // The same request again, after a lost reply.
                if let Some(saved) = find_task(&tx, edit.id)? {
                    return Ok(saved);
                }
                None
            }
        };
        let title = edit.title.trim();
        if let Some(saved) = &saved {
            ensure!(
                saved.project_id == edit.project_id,
                "A task stays in its project"
            );
            ensure!(
                saved.state != BoardState::Working,
                "Stop the agent before changing this task"
            );
            // Another owner cannot open the previous one's conversation; the
            // runner turns it into a handoff note.
            tx.execute(
                "UPDATE ion_board_tasks SET goal_id=?,parent_id=?,title=?,detail=?,owner=?,revision=revision+1,updated_at=? WHERE id=?",
                params![edit.goal_id.map(|v| v.to_string()), edit.parent_id.map(|v| v.to_string()), title, edit.detail,
                    edit.owner.map(|v| v.to_string()), now, edit.id.to_string()],
            )?;
        } else {
            let count: u32 =
                tx.query_row("SELECT count(*) FROM ion_board_tasks", [], |row| row.get(0))?;
            ensure!(count < MAX_TASKS, "Remove some finished tasks first");
            let number: u32 = tx.query_row(
                "SELECT COALESCE(max(number),0)+1 FROM ion_board_tasks WHERE project_id=?",
                [edit.project_id.to_string()],
                |row| row.get(0),
            )?;
            tx.execute(
                "INSERT INTO ion_board_tasks VALUES(?,?,?,?,?,?,?,'backlog',?,NULL,NULL,NULL,NULL,1,?,?)",
                params![edit.id.to_string(), number, edit.project_id.to_string(), edit.goal_id.map(|v| v.to_string()),
                    edit.parent_id.map(|v| v.to_string()), title, edit.detail, edit.owner.map(|v| v.to_string()), now, now],
            )?;
        }
        if start {
            set_state(&tx, edit.id, BoardState::Ready, now)?;
        }
        let task = find_task(&tx, edit.id)?.context("Task was not saved")?;
        tx.commit()?;
        Ok(task)
    }

    /// Move a task by hand. Ready also wakes its agent; stopping a working
    /// task is a separate request, because its process has to end first.
    pub(crate) fn board_task(&self, id: Uuid) -> Result<BoardTask> {
        find_task(&self.connect()?, id)?.context("This task was removed")
    }
    pub fn move_board_task(
        &self,
        id: Uuid,
        revision: u64,
        state: BoardState,
        feedback: Option<&str>,
        now: u64,
    ) -> Result<BoardTask> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let saved = current(&tx, id, revision)?;
        ensure!(
            saved.state != BoardState::Working || saved.owner.is_none(),
            "Stop the agent before moving this task"
        );
        ensure!(
            state != BoardState::Working || saved.owner.is_none(),
            "Mark the task Ready to start its agent"
        );
        if let Some(feedback) = feedback.map(str::trim).filter(|text| !text.is_empty()) {
            ensure!(
                state == BoardState::Ready && feedback.chars().count() <= MAX_BOARD_DETAIL,
                "Send a message of at most {MAX_BOARD_DETAIL} characters when you return a task"
            );
            tx.execute(
                "UPDATE ion_board_tasks SET feedback=? WHERE id=?",
                params![feedback, id.to_string()],
            )?;
        }
        set_state(&tx, id, state, now)?;
        let task = find_task(&tx, id)?.context("Task was not saved")?;
        tx.commit()?;
        Ok(task)
    }

    /// Subtasks move up to the removed task's parent.
    pub fn remove_board_task(&self, id: Uuid, revision: u64, now: u64) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let saved = current(&tx, id, revision)?;
        ensure!(
            saved.state != BoardState::Working || saved.owner.is_none(),
            "Stop the agent before removing this task"
        );
        tx.execute(
            "UPDATE ion_board_tasks SET parent_id=?,revision=revision+1,updated_at=? WHERE parent_id=?",
            params![saved.parent_id.map(|v| v.to_string()), now, id.to_string()],
        )?;
        unwake(&tx, id)?;
        tx.execute("DELETE FROM ion_board_tasks WHERE id=?", [id.to_string()])?;
        tx.commit()?;
        Ok(())
    }

    /// Waiting tasks keep their place in line for the new owner.
    pub fn reassign_agent_tasks(&self, from: Uuid, to: Option<Uuid>, now: u64) -> Result<usize> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(to != Some(from), "Choose a different agent");
        if let Some(to) = to {
            ensure!(agent_exists(&tx, to)?, "This agent was removed");
        }
        let moved = tx.execute(
            "UPDATE ion_board_tasks SET owner=?,revision=revision+1,updated_at=? WHERE owner=? AND state NOT IN ('working','done','canceled')",
            params![to.map(|v| v.to_string()), now, from.to_string()],
        )?;
        tx.commit()?;
        Ok(moved)
    }

    pub fn pause_agent(&self, agent: Uuid, paused: bool) -> Result<()> {
        let db = self.connect()?;
        if paused {
            ensure!(agent_exists(&db, agent)?, "This agent was removed");
            db.execute(
                "INSERT OR IGNORE INTO ion_paused_agents VALUES(?)",
                [agent.to_string()],
            )?;
        } else {
            db.execute(
                "DELETE FROM ion_paused_agents WHERE agent_id=?",
                [agent.to_string()],
            )?;
        }
        Ok(())
    }

    /// Set or clear a budget. Changing the limit ends an earlier override.
    pub fn save_work_budget(
        &self,
        scope: BudgetScope,
        id: Uuid,
        budget: &WorkBudget,
    ) -> Result<()> {
        ensure!(
            [budget.tokens, budget.minutes, budget.runs]
                .into_iter()
                .flatten()
                .all(|limit| (1..=1_000_000_000_000).contains(&limit)),
            "A limit must be at least 1"
        );
        let db = self.connect()?;
        let key = params![tag(scope)?, id.to_string()];
        if budget.is_empty() {
            db.execute("DELETE FROM ion_work_budgets WHERE scope=? AND id=?", key)?;
        } else {
            db.execute(
                "INSERT INTO ion_work_budgets VALUES(?1,?2,?3,NULL) ON CONFLICT(scope,id) DO UPDATE SET body=excluded.body,override_month=NULL",
                params![tag(scope)?, id.to_string(), serde_json::to_string(budget)?],
            )?;
        }
        Ok(())
    }

    /// Let work continue past the limit until this month ends.
    pub fn override_work_budget(
        &self,
        scope: BudgetScope,
        id: Uuid,
        allow: bool,
        now: u64,
    ) -> Result<()> {
        let changed = self.connect()?.execute(
            "UPDATE ion_work_budgets SET override_month=? WHERE scope=? AND id=?",
            params![allow.then(|| month(now).0), tag(scope)?, id.to_string()],
        )?;
        ensure!(changed == 1, "This budget was removed");
        Ok(())
    }

    /// The budget that stops this agent in this project, if one does.
    pub(crate) fn stopping_budget(
        &self,
        agent: Uuid,
        project: Uuid,
        now: u64,
    ) -> Result<Option<BudgetScope>> {
        Ok(budgets(&self.connect()?, now)?
            .into_iter()
            .find(|status| {
                status.stops()
                    && status.id
                        == match status.scope {
                            BudgetScope::Agent => agent,
                            BudgetScope::Project => project,
                        }
            })
            .map(|status| status.scope))
    }

    pub(crate) fn board_has_wakes(&self) -> Result<bool> {
        Ok(self.connect()?.query_row(
            "SELECT EXISTS(SELECT 1 FROM ion_agent_wakes)",
            [],
            |row| row.get(0),
        )?)
    }

    /// Take the oldest woken task whose agent is free. `limit` gives how many
    /// tasks that agent may work on at once, or why it never can. Projects in
    /// `held` have an agent editing their folder directly.
    pub(crate) fn claim_board_task(
        &self,
        limit: impl Fn(Uuid) -> Result<u16, &'static str>,
        held: &HashSet<Uuid>,
        now: u64,
    ) -> Result<Option<ClaimedTask>> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let waiting: Vec<BoardTask> = tx
            .prepare(&format!(
                "SELECT {} FROM ion_agent_wakes w JOIN ion_board_tasks t ON t.id=w.task_id
                 WHERE t.state='ready' AND t.owner IS NOT NULL AND t.owner NOT IN (SELECT agent_id FROM ion_paused_agents)
                 ORDER BY w.created_at,t.number LIMIT 64",
                TASK.split(',').map(|column| format!("t.{column}")).collect::<Vec<_>>().join(",")
            ))?
            .query_map([], task)?
            .collect::<rusqlite::Result<_>>()?;
        let stopped: BTreeSet<(String, Uuid)> = budgets(&tx, now)?
            .into_iter()
            .filter(WorkBudgetStatus::stops)
            .map(|status| Ok((tag(status.scope)?, status.id)))
            .collect::<Result<_>>()?;
        for waiting in waiting {
            let owner = waiting.owner.context("Woken task has no owner")?;
            let over = stopped.contains(&("agent".into(), owner))
                || stopped.contains(&("project".into(), waiting.project_id));
            if over {
                unwake(&tx, waiting.id)?;
                block(
                    &tx,
                    waiting.id,
                    "The monthly budget is used up. Raise it or allow more work, then start this again",
                    now,
                )?;
                continue;
            }
            let limit = match limit(owner) {
                Ok(limit) => limit,
                Err(reason) => {
                    unwake(&tx, waiting.id)?;
                    block(&tx, waiting.id, reason, now)?;
                    continue;
                }
            };
            if held.contains(&waiting.project_id) {
                continue;
            }
            let working: u16 = tx.query_row(
                "SELECT count(*) FROM ion_board_tasks WHERE owner=? AND state='working'",
                [owner.to_string()],
                |row| row.get(0),
            )?;
            if working >= limit.max(1) {
                continue;
            }
            let claim = Uuid::new_v4();
            let feedback: Option<String> = tx.query_row(
                "SELECT feedback FROM ion_board_tasks WHERE id=?",
                [waiting.id.to_string()],
                |row| row.get(0),
            )?;
            let taken = tx.execute(
                "UPDATE ion_board_tasks SET state='working',claim=?,note=NULL,feedback=NULL,revision=revision+1,updated_at=? WHERE id=? AND state='ready' AND claim IS NULL",
                params![claim.to_string(), now, waiting.id.to_string()],
            )?;
            if taken != 1 {
                continue;
            }
            unwake(&tx, waiting.id)?;
            let task = find_task(&tx, waiting.id)?.context("Claimed task disappeared")?;
            let claimed = ClaimedTask {
                claim,
                feedback,
                goal: task
                    .goal_id
                    .map(|id| find_goal(&tx, id))
                    .transpose()?
                    .flatten(),
                parent: task
                    .parent_id
                    .map(|id| find_task(&tx, id))
                    .transpose()?
                    .flatten(),
                task,
            };
            tx.commit()?;
            return Ok(Some(claimed));
        }
        tx.commit()?;
        Ok(None)
    }

    /// Record the conversation an agent is about to work in, as one run.
    pub(crate) fn begin_agent_run(
        &self,
        run: Uuid,
        agent: Uuid,
        project: Uuid,
        thread: Uuid,
        now: u64,
    ) -> Result<()> {
        self.connect()?.execute(
            "INSERT INTO ion_agent_runs VALUES(?,?,?,?,?,NULL)",
            params![
                run.to_string(),
                agent.to_string(),
                project.to_string(),
                thread.to_string(),
                now
            ],
        )?;
        Ok(())
    }
    pub(crate) fn end_agent_run(&self, run: Uuid, now: u64) -> Result<()> {
        self.connect()?.execute(
            "UPDATE ion_agent_runs SET ended_at=? WHERE id=? AND ended_at IS NULL",
            params![now, run.to_string()],
        )?;
        Ok(())
    }
    pub(crate) fn set_board_thread(&self, claimed: &ClaimedTask, thread: Uuid) -> Result<bool> {
        Ok(self.connect()?.execute(
            "UPDATE ion_board_tasks SET thread=?,revision=revision+1 WHERE id=? AND claim=?",
            params![
                thread.to_string(),
                claimed.task.id.to_string(),
                claimed.claim.to_string()
            ],
        )? == 1)
    }

    /// Settle a claim. A wake-up that arrived meanwhile starts the task again.
    pub(crate) fn finish_board_task(
        &self,
        task: Uuid,
        claim: Uuid,
        result: Result<&str, &str>,
        now: u64,
    ) -> Result<bool> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let woken: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM ion_agent_wakes WHERE task_id=?)",
            [task.to_string()],
            |row| row.get(0),
        )?;
        let (state, note) = match result {
            Ok(_) if woken => (BoardState::Ready, None),
            Ok(note) => (BoardState::Review, Some(note)),
            Err(note) => (BoardState::Blocked, Some(note)),
        };
        if state == BoardState::Blocked {
            unwake(&tx, task)?;
        }
        let note = note.map(|note| note.trim().chars().take(MAX_NOTE).collect::<String>());
        let settled = tx.execute(
            "UPDATE ion_board_tasks SET state=?,claim=NULL,note=?,revision=revision+1,updated_at=? WHERE id=? AND claim=?",
            params![tag(state)?, note, now, task.to_string(), claim.to_string()],
        )? == 1;
        tx.commit()?;
        Ok(settled)
    }

    /// Remember how to collect work another computer does.
    pub(crate) fn keep_errand(&self, thread: Uuid, away: &impl serde::Serialize) -> Result<()> {
        self.connect()?.execute(
            "INSERT OR REPLACE INTO ion_errands VALUES(?,?)",
            params![thread.to_string(), serde_json::to_string(away)?],
        )?;
        Ok(())
    }
    pub(crate) fn forget_errand(&self, thread: Uuid) {
        let removed = self.connect().and_then(|db| {
            Ok(db.execute(
                "DELETE FROM ion_errands WHERE thread=?",
                [thread.to_string()],
            )?)
        });
        if let Err(error) = removed {
            eprintln!("Errand record: {error:#}");
        }
    }
    /// Board tasks another computer went on with while this one was away.
    /// Reviews and workflow steps start again by themselves.
    pub(crate) fn errands_to_pick_up<T: serde::de::DeserializeOwned>(
        &self,
    ) -> Result<Vec<(BoardTask, Uuid, T)>> {
        let db = self.connect()?;
        db.execute(
            "DELETE FROM ion_errands WHERE thread NOT IN (SELECT thread FROM ion_board_tasks WHERE claim IS NOT NULL AND thread IS NOT NULL)",
            [],
        )?;
        let found: Vec<(Uuid, Uuid, String)> = db
            .prepare("SELECT t.id,t.claim,e.body FROM ion_errands e JOIN ion_board_tasks t ON t.thread=e.thread WHERE t.claim IS NOT NULL")?
            .query_map([], |row| Ok((id(row, 0)?, id(row, 1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        found
            .into_iter()
            .map(|(task, claim, body)| {
                let task = find_task(&db, task)?.context("This task was removed")?;
                Ok((task, claim, serde_json::from_str(&body)?))
            })
            .collect()
    }

    /// Claims left by a daemon that stopped. Their agents may have changed
    /// files, so a person decides what happens next. Work on another computer
    /// went on and keeps its claim.
    pub(crate) fn release_board_claims(&self, now: u64) -> Result<usize> {
        let db = self.connect()?;
        db.execute(
            "UPDATE ion_agent_runs SET ended_at=? WHERE ended_at IS NULL",
            [now],
        )?;
        Ok(db.execute(
            "UPDATE ion_board_tasks SET state='blocked',claim=NULL,note='Ion restarted while the agent was working. Check its changes, then start it again',revision=revision+1,updated_at=?
             WHERE claim IS NOT NULL AND (thread IS NULL OR thread NOT IN (SELECT thread FROM ion_errands))",
            [now],
        )?)
    }
}

pub(super) fn set_state(db: &Connection, id: Uuid, state: BoardState, now: u64) -> Result<()> {
    db.execute(
        "UPDATE ion_board_tasks SET state=?,note=CASE WHEN ?1 IN ('ready','backlog') THEN NULL ELSE note END,revision=revision+1,updated_at=? WHERE id=?",
        params![tag(state)?, now, id.to_string()],
    )?;
    if state == BoardState::Ready {
        wake(db, id, now)
    } else {
        unwake(db, id)
    }
}
pub(super) fn block(db: &Connection, id: Uuid, note: &str, now: u64) -> Result<()> {
    db.execute(
        "UPDATE ion_board_tasks SET state='blocked',note=?,revision=revision+1,updated_at=? WHERE id=?",
        params![note, now, id.to_string()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
