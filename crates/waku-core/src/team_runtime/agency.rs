//! Moving an agency on: hand out work whose turn has come, let the lead of
//! whoever finished something review it, and bring accepted work into the
//! project. The rules are in the protocol and the store; this runs them.
use super::agent_run::{AgentRun, WorkFolder};
use super::board::BoardJob;
use super::*;
use crate::control::{ReviewJob, Verdict};
use crate::delivery::{Delivery, deliver};
use crate::teams::stages::{tail, verdict};
use waku_protocol::board::BoardTask;

/// A review is read in full by whoever fixes it; this keeps it readable.
const REVIEW_LIMIT: usize = 12 * 1024;

fn review_message(task: &BoardTask, lead: &AgentProfile, answer: &str, changes: &str) -> String {
    format!(
        "{}\n\nSomeone on your team finished a task. Decide whether it can be used as it is. You did not make it, so look at the files yourself instead of trusting the report, and run the project's checks where there are any. Do not change anything.\n\nThe task (#{}): {}\n{}\n\nTheir report:\n{}\n\nFiles changed:\n{}\n\nPass it when it does what was asked and nothing in it would hurt a user, the owner or the next person's work. Matters of taste are not a reason to send it back; mention them and pass.\n\nFinish with a line that is exactly `VERDICT: PASS` or `VERDICT: FAIL`. On FAIL, first list what has to change, most important first, each with the file and how to tell it is fixed.",
        lead.instructions.trim(),
        task.number,
        task.title,
        task.detail.trim(),
        tail(answer.trim(), REVIEW_LIMIT),
        if changes.is_empty() { "none" } else { changes },
    )
}
fn conflict_message(files: &[String]) -> String {
    format!(
        "Your work is accepted, but the project changed meanwhile in {}. Merge the project's current branch into yours, keep what both sides meant, run the checks and finish again.",
        files.join(", ")
    )
}

impl TeamRuntime {
    /// Look for what comes next in every agency. Reviews share the places for
    /// board tasks, so leads and makers together never exceed them.
    pub(super) fn poll_agencies(self: &Arc<Self>) -> Result<()> {
        if self.stopping.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut jobs = self.board_jobs.lock();
        let room = board::MAX_BOARD_JOBS.saturating_sub(jobs.len());
        let (changed, reviews) = self.control.advance_agencies(room, unix_time())?;
        for job in reviews {
            let cancelled = Arc::new(AtomicBool::new(false));
            let (runtime, cancel, id) = (self.clone(), cancelled.clone(), job.task.id);
            let thread = thread::Builder::new()
                .name(format!("ion-review-{id}"))
                .spawn(move || runtime.run_review(&job, &cancel))?;
            jobs.insert(id, BoardJob::reading(cancelled, thread));
        }
        drop(jobs);
        if changed {
            self.publisher().tasks_changed();
        }
        Ok(())
    }

    fn run_review(self: Arc<Self>, job: &ReviewJob, cancelled: &AtomicBool) {
        let answer = self.review(job, cancelled);
        if self.stopping.load(Ordering::Acquire) {
            // The next launch reviews it again.
            return;
        }
        let now = unix_time();
        let settled = match &answer {
            Ok(text) => match verdict(text) {
                Some(true) => match self.accept_agency_task(job.task.id) {
                    Ok(None) => Ok(()),
                    Ok(Some(files)) => {
                        let message = conflict_message(&files);
                        self.control
                            .finish_review(job, Verdict::Fail(&message), now)
                    }
                    Err(error) => {
                        let reason = bounded_reason(&error);
                        self.control
                            .finish_review(job, Verdict::Unclear(&reason), now)
                    }
                },
                Some(false) => {
                    self.control
                        .finish_review(job, Verdict::Fail(tail(text, REVIEW_LIMIT)), now)
                }
                None => self.control.finish_review(
                    job,
                    Verdict::Unclear("Its lead looked at it but gave no verdict. Decide yourself"),
                    now,
                ),
            },
            Err(error) => {
                let reason = format!(
                    "Its lead could not review it: {}. Look at the result yourself",
                    bounded_reason(error).trim_end_matches('.')
                );
                self.control
                    .finish_review(job, Verdict::Unclear(&reason), now)
            }
        };
        if let Err(error) = settled {
            eprintln!("Agency review: {error:#}");
        }
        self.publisher().tasks_changed();
        self.wake();
    }

    fn review(&self, job: &ReviewJob, cancelled: &AtomicBool) -> Result<String> {
        let lead = self
            .control
            .load()?
            .records
            .into_iter()
            .find_map(|record| match record {
                waku_protocol::control::ControlRecord::Agent(agent) if agent.id == job.lead => {
                    Some(agent)
                }
                _ => None,
            })
            .context("The lead was removed")?;
        let session = self.task_conversation(&job.task)?;
        let answer = closing_answer(session.as_ref())
            .or_else(|| job.task.note.clone())
            .unwrap_or_default();
        let folder = match session.map(|session| session.workspace) {
            Some(SessionWorkspace::Worktree { path, branch }) if path.is_dir() => WorkFolder {
                path,
                branch: Some(branch),
            },
            _ => WorkFolder {
                path: self.project_path(job.task.project_id)?,
                branch: None,
            },
        };
        let changes = crate::command_env::plain_command("git")
            .args(["status", "--short", "--untracked-files=all"])
            .current_dir(&folder.path)
            .output()
            .map(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .take(200)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        self.run_agent_in_thread(
            AgentRun {
                thread: job.thread,
                runtime_id: Uuid::new_v4(),
                project_id: job.task.project_id,
                title: format!("Review #{} {}", job.task.number, job.task.title),
                prompt: review_message(&job.task, &lead, &answer, &changes),
                agent: &lead,
                folder: &folder,
                resume: false,
                reading: true,
            },
            cancelled,
        )
    }

    /// What is known about a launched product, for the tasks of its agency.
    pub(super) fn product_digest(&self, task: &BoardTask) -> Option<String> {
        let agency = self.control.agency_of_task(task.id).ok()??;
        let launched = agency.task(task.id)?.stage >= waku_protocol::agency::Stage::Launch;
        launched
            .then(|| self.outreach.digest(agency.project_id))
            .flatten()
    }

    fn task_conversation(&self, task: &BoardTask) -> Result<Option<AgentSession>> {
        let Some(thread) = task.thread else {
            return Ok(None);
        };
        let mut state = self.state.lock();
        let Some(session) = state.session_mut(thread) else {
            return Ok(None);
        };
        self.store.hydrate(session)?;
        Ok(Some(session.clone()))
    }

    /// Bring a task's work into the project and close it. Returns the files
    /// that stand in the way when the project changed meanwhile.
    pub(crate) fn accept_agency_task(&self, id: Uuid) -> Result<Option<Vec<String>>> {
        let task = self.control.board_task(id)?;
        let session = self.task_conversation(&task)?;
        if let Some(SessionWorkspace::Worktree { path, .. }) =
            session.as_ref().map(|session| &session.workspace)
        {
            let project = self.project_path(task.project_id)?;
            if path.is_dir()
                && let Delivery::Conflict { files } = deliver(
                    &project,
                    path,
                    &format!("{} (#{})", task.title, task.number),
                )?
            {
                return Ok(Some(files));
            }
        }
        let answer = closing_answer(session.as_ref()).unwrap_or_default();
        self.control.accept_agency_task(id, &answer, unix_time())?;
        Ok(None)
    }
}

fn closing_answer(session: Option<&AgentSession>) -> Option<String> {
    session?
        .messages
        .iter()
        .rev()
        .find(|m| m.role == MessageRole::Assistant && !m.content.trim().is_empty())
        .map(|message| message.content.clone())
}

#[cfg(test)]
mod tests;
