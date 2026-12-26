//! Several agents at once. Each works in its own Git worktree that starts from
//! the run's current files. Their changes are joined only when every agent has
//! finished and the changes fit together; otherwise nothing in the run moves.
use super::agent_run::{AgentRun, WorkFolder};
use super::stages::StageResult;
use super::*;
use crate::teams::stages::{OwnedBranch, OwnedStage, tail};
use waku_protocol::control::{AutomationWorktree, branch_task};

/// Kept per agent, so the next step reads something about all of them.
const ANSWER_LIMIT: usize = 3 * 1024;

fn git(folder: &Path, arguments: &[&str], input: Option<&[u8]>) -> Result<std::process::Output> {
    use std::io::Write as _;
    use std::process::Stdio;
    let mut child = crate::command_env::plain_command("git")
        .args(arguments)
        .current_dir(folder)
        .env("GIT_AUTHOR_NAME", "Ion")
        .env("GIT_AUTHOR_EMAIL", "ion@localhost")
        .env("GIT_COMMITTER_NAME", "Ion")
        .env("GIT_COMMITTER_EMAIL", "ion@localhost")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Git could not be started")?;
    // Written beside the reads below, so a large change cannot block either side.
    let writer = input.zip(child.stdin.take()).map(|(bytes, mut stdin)| {
        let bytes = bytes.to_vec();
        thread::spawn(move || stdin.write_all(&bytes))
    });
    let output = child.wait_with_output()?;
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok(output)
}
fn git_text(folder: &Path, arguments: &[&str]) -> Result<String> {
    let output = git(folder, arguments, None)?;
    ensure!(
        output.status.success(),
        "Git could not join the changes: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Join every finished copy into the run's folder, or change nothing. `copies`
/// pairs each name with its folder; `base` is the commit they all started from.
pub(super) fn join_changes(run: &Path, base: &str, copies: &[(String, PathBuf)]) -> Result<()> {
    let mut joined = base.to_owned();
    for (name, folder) in copies {
        // A snapshot has no history. Give it the shared start as its parent, so
        // Git compares what each agent changed rather than whole folders.
        let snapshot = crate::checkpoint::capture_worktree_commit(folder)?;
        let files = git_text(run, &["rev-parse", &format!("{snapshot}^{{tree}}")])?;
        let theirs = git_text(run, &["commit-tree", &files, "-p", base, "-m", name])?;
        let merged = git(
            run,
            &[
                "merge-tree",
                "--write-tree",
                "--name-only",
                &joined,
                &theirs,
            ],
            None,
        )?;
        let text = String::from_utf8_lossy(&merged.stdout).into_owned();
        let mut lines = text.lines();
        let tree = lines.next().unwrap_or_default().trim().to_owned();
        match merged.status.code() {
            Some(0) => {}
            Some(1) => {
                let files: Vec<&str> = lines.take_while(|line| !line.trim().is_empty()).collect();
                bail!(
                    "{name} changed the same lines as another agent in {}. Nothing was joined; every agent's work is still in its own task",
                    files.join(", ")
                );
            }
            _ => bail!(
                "Git could not join the changes (this needs Git 2.38 or newer): {}",
                String::from_utf8_lossy(&merged.stderr).trim()
            ),
        }
        joined = git_text(
            run,
            &["commit-tree", &tree, "-p", &joined, "-m", "Join work"],
        )?;
    }
    // Someone may have edited the run's folder meanwhile; never write over that.
    let now = crate::checkpoint::capture_worktree_commit(run)?;
    let tree = |commit: &str| git_text(run, &["rev-parse", &format!("{commit}^{{tree}}")]);
    ensure!(
        tree(&now)? == tree(base)?,
        "The run's files changed while its agents were working. Nothing was joined"
    );
    let change = git(
        run,
        &["diff", "--binary", "--full-index", base, &joined],
        None,
    )?;
    ensure!(
        change.status.success(),
        "Git could not read the joined changes"
    );
    if change.stdout.is_empty() {
        return Ok(());
    }
    // Paths in the change start at the top of the repository.
    let top = PathBuf::from(git_text(run, &["rev-parse", "--show-toplevel"])?);
    let applied = git(
        &top,
        &["apply", "--binary", "--whitespace=nowarn", "-"],
        Some(&change.stdout),
    )?;
    ensure!(
        applied.status.success(),
        "Git could not write the joined changes: {}",
        String::from_utf8_lossy(&applied.stderr).trim()
    );
    Ok(())
}

impl TeamRuntime {
    pub(super) fn run_together(
        &self,
        stage: &OwnedStage,
        branches: &[OwnedBranch],
        worktree: &AutomationWorktree,
        cancelled: &AtomicBool,
    ) -> Result<StageResult> {
        ensure!(
            branches.len() >= 2,
            "Choose at least two agents to work together"
        );
        let base = crate::checkpoint::capture_worktree_commit(&worktree.path)?;
        let mut folders = Vec::new();
        for branch in branches {
            let created = self.executor.create_worktree(
                &worktree.path,
                stage.project_id,
                Uuid::new_v4(),
                &format!("{} {}", stage.title, branch.agent.name),
                Some(&base),
            )?;
            folders.push(WorkFolder {
                path: created.path,
                branch: Some(created.branch),
            });
        }
        let answers: Vec<Result<String>> = thread::scope(|scope| {
            let workers: Vec<_> = branches
                .iter()
                .zip(&folders)
                .enumerate()
                .map(|(index, (branch, folder))| {
                    scope.spawn(move || {
                        self.run_agent_in_thread(
                            AgentRun {
                                thread: branch_task(stage.task, index),
                                runtime_id: Uuid::new_v4(),
                                project_id: stage.project_id,
                                title: format!(
                                    "{} · {} · {}",
                                    stage.name, stage.title, branch.agent.name
                                ),
                                agent: &branch.agent,
                                prompt: branch.prompt.clone(),
                                folder,
                                resume: false,
                                reading: false,
                            },
                            cancelled,
                        )
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| {
                    worker
                        .join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("The agent stopped unexpectedly")))
                })
                .collect()
        });
        // One agent that failed does not throw the others' work away, but the
        // step is not done either, so the user decides.
        let failed: Vec<String> = branches
            .iter()
            .zip(&answers)
            .filter_map(|(branch, answer)| {
                let error = answer.as_ref().err()?;
                Some(format!("{}: {error:#}", branch.agent.name))
            })
            .collect();
        ensure!(
            failed.is_empty(),
            "{}. Nothing was joined; finished work is still in its own task",
            failed.join("; ")
        );
        let copies: Vec<(String, PathBuf)> = branches
            .iter()
            .zip(&folders)
            .map(|(branch, folder)| (branch.agent.name.clone(), folder.path.clone()))
            .collect();
        join_changes(&worktree.path, &base, &copies)?;
        let summary = branches
            .iter()
            .zip(answers)
            .map(|(branch, answer)| {
                let answer = answer.unwrap_or_default();
                format!(
                    "{}:\n{}",
                    branch.agent.name,
                    tail(answer.trim(), ANSWER_LIMIT)
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        Ok(StageResult {
            passed: true,
            summary,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Repository(PathBuf);
    impl Repository {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("ion-together-{}", Uuid::new_v4()));
            std::fs::create_dir_all(root.join("run")).unwrap();
            let run = root.join("run");
            for arguments in [&["init", "-q"][..], &["config", "core.autocrlf", "false"]] {
                git_text(&run, arguments).unwrap();
            }
            std::fs::write(run.join("shared.txt"), "one\ntwo\nthree\nfour\nfive\n").unwrap();
            git_text(&run, &["add", "-A"]).unwrap();
            git_text(&run, &["commit", "-qm", "start"]).unwrap();
            // Earlier steps leave work that nobody has committed.
            std::fs::write(run.join("earlier.txt"), "from an earlier step\n").unwrap();
            Self(root)
        }
        fn run(&self) -> PathBuf {
            self.0.join("run")
        }
        fn copy(&self, name: &str, base: &str) -> (String, PathBuf) {
            let path = self.0.join(name);
            let arguments = ["worktree", "add", "-q", "--detach"];
            let target = path.to_string_lossy().into_owned();
            git_text(&self.run(), &[&arguments[..], &[&target, base]].concat()).unwrap();
            (name.to_owned(), path)
        }
        fn read(&self, file: &str) -> String {
            std::fs::read_to_string(self.run().join(file)).unwrap()
        }
    }
    impl Drop for Repository {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn separate_changes_to_one_file_and_new_files_are_joined() {
        let repository = Repository::new();
        let run = repository.run();
        let base = crate::checkpoint::capture_worktree_commit(&run).unwrap();
        let (api, web) = (repository.copy("API", &base), repository.copy("Web", &base));
        assert!(
            api.1.join("earlier.txt").is_file(),
            "copies see earlier steps"
        );
        std::fs::write(api.1.join("shared.txt"), "ONE\ntwo\nthree\nfour\nfive\n").unwrap();
        std::fs::write(api.1.join("logo.bin"), [0, 159, 146, 150]).unwrap();
        std::fs::write(web.1.join("shared.txt"), "one\ntwo\nthree\nfour\nFIVE\n").unwrap();
        // An agent that commits on its own is joined just the same.
        git_text(&web.1, &["commit", "-qam", "mine"]).unwrap();
        std::fs::remove_file(web.1.join("earlier.txt")).unwrap();
        join_changes(&run, &base, &[api, web]).unwrap();
        assert_eq!(
            repository.read("shared.txt"),
            "ONE\ntwo\nthree\nfour\nFIVE\n"
        );
        assert_eq!(
            std::fs::read(run.join("logo.bin")).unwrap(),
            [0, 159, 146, 150]
        );
        assert!(!run.join("earlier.txt").exists());
    }

    #[test]
    fn clashing_or_outdated_work_changes_nothing() {
        let repository = Repository::new();
        let run = repository.run();
        let base = crate::checkpoint::capture_worktree_commit(&run).unwrap();
        let (api, web) = (repository.copy("API", &base), repository.copy("Web", &base));
        std::fs::write(api.1.join("shared.txt"), "API\ntwo\nthree\nfour\nfive\n").unwrap();
        std::fs::write(web.1.join("shared.txt"), "Web\ntwo\nthree\nfour\nfive\n").unwrap();
        let error = join_changes(&run, &base, &[api.clone(), web]).unwrap_err();
        let error = error.to_string();
        assert!(error.starts_with("Web changed the same lines") && error.contains("shared.txt"));
        assert!(repository.read("shared.txt").starts_with("one\n"));
        // The user edits the run's folder while an agent is still working.
        std::fs::write(run.join("mine.txt"), "by hand\n").unwrap();
        let error = join_changes(&run, &base, &[api]).unwrap_err();
        assert!(error.to_string().contains("changed while"));
        assert!(repository.read("shared.txt").starts_with("one\n"));
    }
}
