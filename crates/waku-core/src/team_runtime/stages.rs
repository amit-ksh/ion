//! Live work for workflow stages Ion runs itself. An agent stage is an ordinary
//! harness session in the run's worktree, so every client can watch it, answer
//! its questions and continue it afterwards. A check stage is a plain process.
use super::agent_run::{AgentRun, WorkFolder};
use super::*;
use crate::teams::stages::{OwnedStage, tail, verdict};
use std::{
    collections::VecDeque,
    io::Read,
    process::{ExitStatus, Stdio},
};
use waku_protocol::control::{AutomationWorktree, StageAction, StageCommand};

const MAX_STAGE_JOBS: usize = 8;
const COMMAND_TAIL: usize = 4 * 1024;

pub(super) struct StageJob {
    pub cancelled: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}
pub(super) struct StageResult {
    pub passed: bool,
    pub summary: String,
}

impl TeamRuntime {
    pub(super) fn poll_stages(self: &Arc<Self>) -> Result<()> {
        let mut jobs = self.stage_jobs.lock();
        let finished: Vec<Uuid> = jobs
            .iter()
            .filter(|(_, job)| job.thread.is_finished())
            .map(|(task, _)| *task)
            .collect();
        for task in finished {
            if let Some(job) = jobs.remove(&task)
                && job.thread.join().is_err()
            {
                eprintln!("Workflow stage worker panicked: {task}");
            }
        }
        for stage in self.coordinator.owned_stages()? {
            if jobs.contains_key(&stage.task) {
                continue;
            }
            // An agent may already have changed files before Ion restarted, so
            // the user decides. Commands were approved to run and can repeat.
            if stage.launched
                && matches!(
                    stage.action,
                    StageAction::Agent { .. } | StageAction::Together { .. }
                )
            {
                self.coordinator
                    .interrupt_stage(&stage, "Ion restarted while this agent was working")?;
                self.publisher().tasks_changed();
                continue;
            }
            if jobs.len() >= MAX_STAGE_JOBS || self.stopping.load(Ordering::Acquire) {
                break;
            }
            let cancelled = Arc::new(AtomicBool::new(false));
            let (runtime, cancel, task) = (self.clone(), cancelled.clone(), stage.task);
            let thread = thread::Builder::new()
                .name(format!("ion-stage-{task}"))
                .spawn(move || runtime.run_stage(&stage, &cancel))?;
            jobs.insert(task, StageJob { cancelled, thread });
        }
        Ok(())
    }

    fn run_stage(self: Arc<Self>, stage: &OwnedStage, cancelled: &Arc<AtomicBool>) {
        // Stopping the run, its deadline and a daemon shutdown all end the work.
        let done = Arc::new(AtomicBool::new(false));
        let watcher = {
            let (runtime, stage) = (self.clone(), stage.clone());
            let (cancelled, done) = (cancelled.clone(), done.clone());
            thread::spawn(move || {
                while !done.load(Ordering::Acquire) {
                    if runtime.stopping.load(Ordering::Acquire)
                        || unix_time() >= stage.deadline
                        || matches!(runtime.coordinator.stage_is_current(&stage), Ok(false))
                    {
                        cancelled.store(true, Ordering::Release);
                    }
                    thread::sleep(Duration::from_millis(500));
                }
            })
        };
        let result = self.stage_worktree(stage).and_then(|worktree| {
            if !self.coordinator.launch_stage(stage, &worktree)? {
                bail!("The workflow moved on before this stage started");
            }
            match &stage.action {
                StageAction::Agent { .. } => self.run_agent(stage, &worktree, cancelled),
                StageAction::Check { commands } => run_checks(commands, &worktree, cancelled),
                StageAction::Together { .. } => {
                    self.run_together(stage, &stage.branches, &worktree, cancelled)
                }
                StageAction::Team => bail!("Team stages use the Teams dispatcher"),
            }
        });
        done.store(true, Ordering::Release);
        let _ = watcher.join();
        // During shutdown the stage stays started; the next launch settles it.
        if !self.stopping.load(Ordering::Acquire) {
            let saved = match result {
                Ok(result) => self.coordinator.finish_stage(
                    stage,
                    result.passed,
                    &result.summary,
                    unix_time(),
                ),
                Err(error) => self
                    .coordinator
                    .interrupt_stage(stage, &bounded_reason(&error)),
            };
            if let Err(error) = saved {
                eprintln!("Workflow stage result: {error:#}");
            }
        }
        self.publisher().tasks_changed();
        self.wake();
    }

    fn stage_worktree(&self, stage: &OwnedStage) -> Result<AutomationWorktree> {
        if let Some(worktree) = &stage.worktree {
            ensure!(
                worktree.path.is_dir(),
                "This run's worktree was removed: {}",
                worktree.path.display()
            );
            return Ok(worktree.clone());
        }
        let project = self
            .state
            .lock()
            .projects
            .iter()
            .find(|project| project.id == stage.project_id)
            .map(|project| project.path.clone())
            .context("Workflow project is unavailable")?;
        let created = self.executor.create_worktree(
            &project,
            stage.project_id,
            stage.run,
            &stage.name,
            None,
        )?;
        Ok(AutomationWorktree {
            path: created.path,
            branch: created.branch,
        })
    }

    fn run_agent(
        &self,
        stage: &OwnedStage,
        worktree: &AutomationWorktree,
        cancelled: &AtomicBool,
    ) -> Result<StageResult> {
        let agent = stage
            .agent
            .as_ref()
            .context("This stage's agent no longer exists")?;
        // A stopped or crashed agent said nothing about the work itself, so it
        // must never be read as a failed review and sent round the loop.
        let answer = self.run_agent_in_thread(
            AgentRun {
                thread: stage.task,
                runtime_id: Uuid::new_v4(),
                project_id: stage.project_id,
                title: format!("{} · {}", stage.name, stage.title),
                agent,
                prompt: stage.prompt.clone(),
                folder: &WorkFolder {
                    path: worktree.path.clone(),
                    branch: Some(worktree.branch.clone()),
                },
                resume: false,
                reading: false,
            },
            cancelled,
        )?;
        if !stage.needs_verdict {
            return Ok(StageResult {
                passed: true,
                summary: answer,
            });
        }
        let passed = verdict(&answer)
            .context("The agent finished without a VERDICT line, so its review cannot be used")?;
        Ok(StageResult {
            passed,
            summary: answer,
        })
    }
}

/// Run approved commands in order and stop at the first failure.
fn run_checks(
    commands: &[StageCommand],
    worktree: &AutomationWorktree,
    cancelled: &AtomicBool,
) -> Result<StageResult> {
    let mut summary = String::new();
    for command in commands {
        let started = Instant::now();
        let (status, output) = run_command(command, &worktree.path, cancelled)?;
        let seconds = started.elapsed().as_secs();
        let verdict = match status {
            Some(status) if status.success() => format!("passed in {seconds}s"),
            Some(status) => format!("failed ({status}) after {seconds}s"),
            None => format!("timed out after {}s", command.timeout_seconds),
        };
        let passed = status.is_some_and(|status| status.success());
        summary.push_str(&format!("$ {}\n{verdict}\n", command.display()));
        // Passing output is noise for the next agent; failures are the evidence.
        if !passed {
            summary.push_str(tail(output.trim_end(), COMMAND_TAIL));
            summary.push('\n');
            return Ok(StageResult {
                passed: false,
                summary,
            });
        }
    }
    Ok(StageResult {
        passed: true,
        summary,
    })
}

/// Keep only the end of a pipe, so a noisy build cannot exhaust memory.
fn drain(mut pipe: impl Read + Send + 'static) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut kept = VecDeque::with_capacity(COMMAND_TAIL * 2);
        let mut chunk = [0; 8192];
        while let Ok(count) = pipe.read(&mut chunk) {
            if count == 0 {
                break;
            }
            kept.extend(&chunk[..count]);
            let excess = kept.len().saturating_sub(COMMAND_TAIL * 2);
            kept.drain(..excess);
        }
        kept.into()
    })
}

/// `None` means the time limit ended the command. Its whole process tree is
/// always gone when this returns.
fn run_command(
    command: &StageCommand,
    directory: &Path,
    cancelled: &AtomicBool,
) -> Result<(Option<ExitStatus>, String)> {
    let program = &command.argv[0];
    // `./gradlew` names a file in the worktree; a bare name is found on PATH.
    let resolved = if program.contains(['/', '\\']) {
        directory.join(program)
    } else {
        crate::command_env::find_executable(program)
            .with_context(|| format!("\"{program}\" is not installed or not on PATH"))?
    };
    let mut process = crate::command_env::command(&resolved);
    process
        .args(&command.argv[1..])
        .current_dir(directory)
        .env_remove(waku_protocol::DAEMON_TOKEN_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0);
    }
    let mut child = crate::command_env::spawn(&mut process)
        .with_context(|| format!("Could not start {}", command.display()))?;
    #[cfg(windows)]
    let tree = match crate::command_env::ProcessTree::attach(&child) {
        Ok(tree) => tree,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };
    let stdout = drain(child.stdout.take().context("Command output is missing")?);
    let stderr = drain(child.stderr.take().context("Command output is missing")?);
    let deadline = Instant::now() + Duration::from_secs(command.timeout_seconds.into());
    let result = loop {
        if cancelled.load(Ordering::Acquire) {
            break Err(anyhow::anyhow!("The check was stopped"));
        }
        if Instant::now() >= deadline {
            break Ok(None);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(Some(status)),
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(error) => break Err(error.into()),
        }
    };
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(windows)]
    drop(tree);
    let _ = child.kill();
    let _ = child.wait();
    let mut output = stdout.join().unwrap_or_default();
    output.extend(stderr.join().unwrap_or_default());
    Ok((result?, String::from_utf8_lossy(&output).into_owned()))
}

#[cfg(test)]
mod tests;
