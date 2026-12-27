//! Agents picking up board tasks. A task starts when it is Ready, its agent is
//! free and no budget stops it. Its conversation is an ordinary one: a person
//! can watch it, answer it and carry it on.
use super::agent_run::{AgentRun, WorkFolder};
use super::*;
use crate::control::ClaimedTask;
use waku_protocol::handoff::handoff_note;

pub(super) const MAX_BOARD_JOBS: usize = 4;

pub(super) struct BoardJob {
    pub cancelled: Arc<AtomicBool>,
    /// Set when the agent edits this project's folder itself.
    direct: Option<Uuid>,
    thread: JoinHandle<()>,
}
impl BoardJob {
    #[cfg(test)]
    pub(super) fn join(self) {
        let _ = self.thread.join();
    }
    /// Work that changes no files of its own.
    pub(super) fn reading(cancelled: Arc<AtomicBool>, thread: JoinHandle<()>) -> Self {
        Self {
            cancelled,
            direct: None,
            thread,
        }
    }
}

/// What the agent reads first. A follow-up in the same conversation needs only
/// what changed.
fn first_message(claimed: &ClaimedTask, agent: &AgentProfile, handoff: Option<&str>) -> String {
    let task = &claimed.task;
    let mut message = String::new();
    if !agent.instructions.trim().is_empty() {
        message.push_str(&format!("{}\n\n", agent.instructions.trim()));
    }
    message.push_str(&format!("Your task (#{}): {}", task.number, task.title));
    if !task.detail.trim().is_empty() {
        message.push_str(&format!("\n\n{}", task.detail.trim()));
    }
    if let Some(parent) = &claimed.parent {
        message.push_str(&format!(
            "\n\nThis is one part of: #{} {}",
            parent.number, parent.title
        ));
    }
    if let Some(goal) = &claimed.goal {
        message.push_str(&format!("\n\nThe goal it serves: {}", goal.title));
        if !goal.detail.trim().is_empty() {
            message.push_str(&format!("\n{}", goal.detail.trim()));
        }
    }
    if !agent.expected_output.trim().is_empty() {
        message.push_str(&format!(
            "\n\nExpected result: {}",
            agent.expected_output.trim()
        ));
    }
    if let Some(handoff) = handoff {
        message.push_str(&format!("\n\n{handoff}"));
    }
    if let Some(feedback) = &claimed.feedback {
        message.push_str(&format!("\n\nWhat to change now:\n{feedback}"));
    }
    message.push_str(
        "\n\nDo only this task. When you finish, say what you changed, how you checked it, and anything a person still has to decide.",
    );
    message
}
fn follow_up(claimed: &ClaimedTask) -> String {
    match &claimed.feedback {
        Some(feedback) => format!("The task came back to you. What to change now:\n{feedback}"),
        None => format!(
            "Continue the task: {}. Check the current files first, because work may have stopped partway.",
            claimed.task.title
        ),
    }
}

impl TeamRuntime {
    pub(super) fn poll_board(self: &Arc<Self>) -> Result<()> {
        let mut jobs = self.board_jobs.lock();
        let finished: Vec<Uuid> = jobs
            .iter()
            .filter(|(_, job)| job.thread.is_finished())
            .map(|(task, _)| *task)
            .collect();
        for task in finished {
            if let Some(job) = jobs.remove(&task)
                && job.thread.join().is_err()
            {
                eprintln!("Board task worker panicked: {task}");
            }
        }
        while jobs.len() < MAX_BOARD_JOBS && !self.stopping.load(Ordering::Acquire) {
            let agents: HashMap<Uuid, AgentProfile> = {
                // Nothing is waiting almost every second; skip loading the library then.
                if !self.control.board_has_wakes()? {
                    break;
                }
                self.control
                    .load()?
                    .records
                    .into_iter()
                    .filter_map(|record| match record {
                        waku_protocol::control::ControlRecord::Agent(agent) => {
                            Some((agent.id, agent))
                        }
                        _ => None,
                    })
                    .collect()
            };
            let held = jobs.values().filter_map(|job| job.direct).collect();
            let claimed = self.control.claim_board_task(
                |id| {
                    agents
                        .get(&id)
                        .map(|agent| agent.max_parallel_tasks)
                        .ok_or("Its agent was removed. Choose another owner")
                },
                &held,
                unix_time(),
            )?;
            let Some(claimed) = claimed else {
                break;
            };
            let agent = claimed
                .task
                .owner
                .and_then(|owner| agents.get(&owner))
                .context("Claimed task has no agent")?
                .clone();
            let project = claimed.task.project_id;
            let direct = self
                .project_path(project)
                .is_ok_and(|path| !crate::checkpoint::is_git_repository(&path))
                .then_some(project);
            let cancelled = Arc::new(AtomicBool::new(false));
            let (runtime, cancel, task) = (self.clone(), cancelled.clone(), claimed.task.id);
            let thread = thread::Builder::new()
                .name(format!("ion-board-{task}"))
                .spawn(move || runtime.run_board_task(&claimed, &agent, &cancel))?;
            jobs.insert(
                task,
                BoardJob {
                    cancelled,
                    direct,
                    thread,
                },
            );
        }
        Ok(())
    }

    /// Ask a working agent to stop. Its task then waits for a person.
    pub(crate) fn stop_board_task(&self, task: Uuid) -> Result<()> {
        let jobs = self.board_jobs.lock();
        let job = jobs
            .get(&task)
            .context("No agent is working on this task")?;
        job.cancelled.store(true, Ordering::Release);
        Ok(())
    }

    fn run_board_task(
        self: Arc<Self>,
        claimed: &ClaimedTask,
        agent: &AgentProfile,
        cancelled: &AtomicBool,
    ) {
        self.publisher().tasks_changed();
        let result = self.work_on_board_task(claimed, agent, cancelled);
        self.settle_board_task(claimed.task.id, claimed.claim, result);
    }

    pub(super) fn settle_board_task(&self, task: Uuid, claim: Uuid, result: Result<String>) {
        // During shutdown the claim stays; the next launch hands it to a person.
        if !self.stopping.load(Ordering::Acquire) {
            let reason;
            let outcome = match &result {
                Ok(answer) => Ok(answer.as_str()),
                Err(error) => {
                    reason = bounded_reason(error);
                    Err(reason.as_str())
                }
            };
            if let Err(error) = self
                .control
                .finish_board_task(task, claim, outcome, unix_time())
            {
                eprintln!("Board task result: {error:#}");
            }
        }
        self.publisher().tasks_changed();
        self.wake();
    }

    fn work_on_board_task(
        &self,
        claimed: &ClaimedTask,
        agent: &AgentProfile,
        cancelled: &AtomicBool,
    ) -> Result<String> {
        let task = &claimed.task;
        let previous = task
            .thread
            .map(|thread| -> Result<Option<AgentSession>> {
                let mut state = self.state.lock();
                let Some(session) = state.session_mut(thread) else {
                    return Ok(None);
                };
                self.store.hydrate(session)?;
                Ok(Some(session.clone()))
            })
            .transpose()?
            .flatten();
        let folder = self.board_folder(claimed, previous.as_ref())?;
        // A conversation belongs to one harness and account. Another owner gets
        // a note about it instead.
        let resume = previous.as_ref().is_some_and(|session| {
            agent.execution.computer.is_none()
                && session.provider == agent.provider
                && session.account_id == agent.account_id
                && session.provider_cursor.is_some()
        });
        let (thread, prompt) = if resume {
            (
                task.thread.context("Conversation missing")?,
                follow_up(claimed),
            )
        } else {
            let handoff = previous.as_ref().map(handoff_note);
            (
                Uuid::new_v4(),
                first_message(claimed, agent, handoff.as_deref()),
            )
        };
        // Whoever reports, answers or decides starts from what is known.
        let prompt = match self.product_digest(task) {
            Some(digest) => format!("{prompt}\n\n{digest}"),
            None => prompt,
        };
        ensure!(
            self.control.set_board_thread(claimed, thread)?,
            "This task changed before its agent started"
        );
        self.run_agent_in_thread(
            AgentRun {
                thread,
                runtime_id: Uuid::new_v4(),
                project_id: task.project_id,
                title: format!("#{} {}", task.number, task.title),
                agent,
                prompt,
                folder: &folder,
                resume,
                reading: false,
            },
            cancelled,
        )
    }

    pub(super) fn project_path(&self, id: Uuid) -> Result<PathBuf> {
        self.state
            .lock()
            .projects
            .iter()
            .find(|project| project.id == id)
            .map(|project| project.path.clone())
            .context("This task's project was removed from Ion")
    }

    /// The task's own worktree, so agents never edit the same files at once.
    /// A project without Git can only be worked on directly.
    fn board_folder(
        &self,
        claimed: &ClaimedTask,
        previous: Option<&AgentSession>,
    ) -> Result<WorkFolder> {
        if let Some(SessionWorkspace::Worktree { path, branch }) =
            previous.map(|session| &session.workspace)
        {
            ensure!(
                path.is_dir(),
                "This task's worktree was removed: {}",
                path.display()
            );
            return Ok(WorkFolder {
                path: path.clone(),
                branch: Some(branch.clone()),
            });
        }
        let project = self.project_path(claimed.task.project_id)?;
        if !crate::checkpoint::is_git_repository(&project) {
            return Ok(WorkFolder {
                path: project,
                branch: None,
            });
        }
        // Accepted agency work arrives on the branch that is open, so the next
        // task has to start there. Other tasks are merged by a person.
        let base = self
            .control
            .agency_of_task(claimed.task.id)?
            .map(|_| "HEAD");
        let created = self.executor.create_worktree(
            &project,
            claimed.task.project_id,
            claimed.task.id,
            &claimed.task.title,
            base,
        )?;
        Ok(WorkFolder {
            path: created.path,
            branch: Some(created.branch),
        })
    }
}

#[cfg(test)]
mod tests;
