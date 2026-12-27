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

/// What a lead reads. `asked` is what it wanted changed last time; without it
/// this is the first look.
fn review_message(
    task: &BoardTask,
    lead: &AgentProfile,
    idea: &str,
    answer: &str,
    changes: &str,
    asked: Option<&str>,
) -> String {
    let look = match asked {
        None => "Pass it when it does what was asked and nothing in it would hurt a user, the owner or the next person's work. Sending it back costs a whole round, so do it only for something that matters that much. Name everything else and pass.".to_owned(),
        Some(asked) => format!(
            "You sent it back before. Check that these points are settled and that nothing that worked got worse:\n{}\n\nDo not look for new wishes. Only something that would really hurt a user, the owner or the next person's work may still send it back; name the rest and pass.",
            tail(asked.trim(), REVIEW_LIMIT)
        ),
    };
    format!(
        "{}\n\nSomeone on your team finished a task. Decide whether it can be used as it is. You did not make it, so look at the files yourself instead of trusting the report, and run the project's checks where there are any. Do not change anything.\n\nWhat the owner wants:\n{}\n\nThe task (#{}): {}\n{}\n\nTheir report:\n{}\n\nFiles changed:\n{}\n\n{look}\n\nFinish with a line that is exactly `VERDICT: PASS` or `VERDICT: FAIL`. On FAIL, first list what has to change, most important first, each with the file and how to tell it is fixed.",
        lead.instructions.trim(),
        idea.trim(),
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
        let answer = match job.lead {
            Some(lead) => self.review(job, lead, cancelled),
            None => Ok("VERDICT: PASS".to_owned()),
        };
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

    fn review(&self, job: &ReviewJob, lead: Uuid, cancelled: &AtomicBool) -> Result<String> {
        let lead = self
            .control
            .load()?
            .records
            .into_iter()
            .find_map(|record| match record {
                waku_protocol::control::ControlRecord::Agent(agent) if agent.id == lead => {
                    Some(agent)
                }
                _ => None,
            })
            .context("The lead was removed")?;
        let session = self.task_conversation(&job.task)?;
        let answer = closing_answer(session.as_ref())
            .or_else(|| job.task.note.clone())
            .unwrap_or_default();
        let agency = self
            .control
            .agency_of_task(job.task.id)?
            .context("The agency ended")?;
        // The maker's last request holds what this lead asked for.
        let asked = agency
            .task(job.task.id)
            .filter(|entry| entry.rounds > 0)
            .and_then(|_| last_request(session.as_ref()));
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
                prompt: review_message(
                    &job.task,
                    &lead,
                    &agency.idea,
                    &answer,
                    &changes,
                    asked.as_deref(),
                ),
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
        let mut brought = Vec::new();
        if let Some(SessionWorkspace::Worktree { path, .. }) =
            session.as_ref().map(|session| &session.workspace)
        {
            let project = self.project_path(task.project_id)?;
            let before = crate::delivery::head(&project).ok();
            let there = path.is_dir();
            if there
                && let Delivery::Conflict { files } = deliver(
                    &project,
                    path,
                    &format!("{} (#{})", task.title, task.number),
                )?
            {
                return Ok(Some(files));
            }
            if let Some(before) = before {
                brought = crate::delivery::changed_since(&project, &before);
            }
            if there && *path != project {
                let work = path.clone();
                thread::spawn(move || crate::delivery::tidy(&work));
            }
        }
        let mut answer = closing_answer(session.as_ref()).unwrap_or_default();
        if !answer.contains(PLAN_MARK)
            && let Some(plan) = planned_in(&brought)
        {
            answer = plan;
        }
        self.control.accept_agency_task(id, &answer, unix_time())?;
        Ok(None)
    }
}

/// Some agents write the list of tasks into the plan instead of their answer.
const PLAN_MARK: &str = "```ion-tasks";
/// The document an agent planned in, among those this task brought along. An
/// older plan must not be carried out again.
fn planned_in(files: &[PathBuf]) -> Option<String> {
    files
        .iter()
        .filter(|path| path.extension().is_some_and(|kind| kind == "md"))
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .find(|text| text.contains(PLAN_MARK))
}
/// What was asked last in a conversation, without the frame around it.
fn last_request(session: Option<&AgentSession>) -> Option<String> {
    let request = session?
        .messages
        .iter()
        .rev()
        .find(|message| message.role == MessageRole::User)?;
    let (_, asked) = request.content.split_once("What to change now:\n")?;
    Some(asked.to_owned())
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
