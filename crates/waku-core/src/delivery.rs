//! Bringing accepted work into the project: what an agent did in its own
//! worktree becomes one merge on the branch the project folder has open. The
//! folder either gets all of it or stays as it was.
use std::path::Path;
use std::process::{Output, Stdio};

use anyhow::{Context, Result, bail, ensure};

/// Files that never belong in a product's history.
const IGNORED: &str = "node_modules/\ndist/\nbuild/\ntarget/\n.venv/\n__pycache__/\n.env\n.env.*\n!.env.example\n*.log\n.DS_Store\n";

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Delivery {
    /// The project now has the work, or there was nothing to bring.
    Done,
    /// The project changed the same lines meanwhile. Nothing was touched.
    Conflict { files: Vec<String> },
}

fn git(folder: &Path, arguments: &[&str]) -> Result<Output> {
    let mut command = crate::command_env::plain_command("git");
    command
        .args(arguments)
        .current_dir(folder)
        // Never wait for a password or an editor nobody can see.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::null());
    // Only when the owner has set no name; their own always wins.
    for (key, value) in [("NAME", "Ion"), ("EMAIL", "ion@localhost")] {
        let configured = crate::command_env::plain_command("git")
            .args(["config", &format!("user.{}", key.to_lowercase())])
            .current_dir(folder)
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|output| output.status.success() && !output.stdout.is_empty());
        if !configured {
            command
                .env(format!("GIT_AUTHOR_{key}"), value)
                .env(format!("GIT_COMMITTER_{key}"), value);
        }
    }
    command.output().context("Git could not be started")
}
fn said(output: &Output) -> String {
    let text = if output.stderr.is_empty() {
        &output.stdout
    } else {
        &output.stderr
    };
    String::from_utf8_lossy(text)
        .trim()
        .chars()
        .take(1_000)
        .collect()
}
fn text(folder: &Path, arguments: &[&str]) -> Result<String> {
    let output = git(folder, arguments)?;
    ensure!(output.status.success(), "{}", said(&output));
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Record everything changed in `folder` as one commit. False when nothing was.
fn commit_all(folder: &Path, title: &str) -> Result<bool> {
    text(folder, &["add", "-A"])?;
    if git(folder, &["diff", "--cached", "--quiet"])?
        .status
        .success()
    {
        return Ok(false);
    }
    // The project's own hooks run: a check that fails is a reason not to
    // accept the work.
    let output = git(folder, &["commit", "-m", title])?;
    ensure!(
        output.status.success(),
        "The work could not be committed: {}",
        said(&output)
    );
    Ok(true)
}

/// Merge the work in `work` into the project folder.
pub(crate) fn deliver(project: &Path, work: &Path, title: &str) -> Result<Delivery> {
    commit_all(work, title)?;
    let head = text(work, &["rev-parse", "HEAD"])?;
    if git(project, &["merge-base", "--is-ancestor", &head, "HEAD"])?
        .status
        .success()
    {
        return Ok(Delivery::Done);
    }
    let merged = git(project, &["merge", "--no-ff", "-m", title, &head])?;
    if merged.status.success() {
        return Ok(Delivery::Done);
    }
    let files: Vec<String> = text(project, &["diff", "--name-only", "--diff-filter=U"])
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    if files.is_empty() {
        // Refused before it began, for example because of unsaved changes.
        bail!(
            "The work could not be brought into the project: {}",
            said(&merged)
        );
    }
    text(project, &["merge", "--abort"])?;
    Ok(Delivery::Conflict { files })
}

pub(crate) fn head(folder: &Path) -> Result<String> {
    text(folder, &["rev-parse", "HEAD"])
}
/// Files that arrived in the project since `before`.
pub(crate) fn changed_since(project: &Path, before: &str) -> Vec<std::path::PathBuf> {
    text(
        project,
        &[
            "diff",
            "--name-only",
            "--relative",
            "--diff-filter=AM",
            before,
            "HEAD",
        ],
    )
    .unwrap_or_default()
    .lines()
    .map(|file| project.join(file))
    .collect()
}

/// Free the space accepted work took: installed packages and build output in
/// its own copy. The files themselves stay, so its conversation can go on.
pub(crate) fn tidy(work: &Path) {
    let cleaned = git(
        work,
        &["clean", "-fdXq", "-e", "!.env", "-e", "!.env.*", "--", "."],
    );
    if let Err(error) = cleaned {
        eprintln!("Tidying {}: {error:#}", work.display());
    }
}

/// Give a folder version history, which every agent needs to work safely.
/// True when it had none.
pub(crate) fn ensure_history(folder: &Path) -> Result<bool> {
    // Inside another repository, such as a home folder with its settings in
    // Git, that history says nothing about files it does not record.
    let recorded = || {
        text(folder, &["rev-parse", "--show-prefix"]).is_ok_and(|prefix| prefix.is_empty())
            || text(folder, &["ls-files", "--", "."]).is_ok_and(|files| !files.is_empty())
    };
    if !crate::checkpoint::is_git_repository(folder) || !recorded() {
        text(folder, &["init", "-b", "main"])?;
    }
    if git(folder, &["rev-parse", "--verify", "HEAD"])?
        .status
        .success()
    {
        return Ok(false);
    }
    let ignore = folder.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(&ignore, IGNORED)?;
    }
    commit_all(folder, "Start")?;
    Ok(true)
}

/// A new, empty project folder.
pub(crate) fn create_project(folder: &Path, name: &str) -> Result<()> {
    ensure!(
        !folder.exists() || folder.read_dir()?.next().is_none(),
        "There is already a folder at {}",
        folder.display()
    );
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join("README.md"), format!("# {}\n", name.trim()))?;
    ensure_history(folder)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("ion-delivery-{}", uuid::Uuid::new_v4())))
        }
        /// A project and one agent's worktree of it.
        fn project_and_work(&self) -> (PathBuf, PathBuf) {
            let (project, work) = (self.0.join("project"), self.0.join("work"));
            create_project(&project, "Trailhead").unwrap();
            text(
                &project,
                &["worktree", "add", "-b", "task", work.to_str().unwrap()],
            )
            .unwrap();
            (project, work)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn accepted_work_arrives_as_one_merge_and_only_once() {
        let folder = Folder::new();
        let (project, work) = folder.project_and_work();
        fs::write(work.join("map.ts"), "export {}\n").unwrap();
        fs::write(work.join(".env"), "KEY=secret\n").unwrap();
        assert_eq!(
            deliver(&project, &work, "Save maps").unwrap(),
            Delivery::Done
        );
        assert!(project.join("map.ts").is_file());
        assert!(
            !project.join(".env").exists(),
            "secrets stay out of history"
        );
        // What was only installed or built there goes; settings stay.
        fs::create_dir_all(work.join("node_modules/a")).unwrap();
        fs::write(work.join("node_modules/a/index.js"), "1").unwrap();
        tidy(&work);
        assert!(!work.join("node_modules").exists());
        assert!(work.join(".env").is_file() && work.join("map.ts").is_file());
        let count = || text(&project, &["rev-list", "--count", "HEAD"]).unwrap();
        let before = count();
        assert_eq!(
            deliver(&project, &work, "Save maps").unwrap(),
            Delivery::Done
        );
        assert_eq!(count(), before);
    }

    #[test]
    fn a_conflict_or_unsaved_changes_leave_the_project_as_it_was() {
        let folder = Folder::new();
        let (project, work) = folder.project_and_work();
        fs::write(work.join("README.md"), "# Theirs\n").unwrap();
        fs::write(project.join("README.md"), "# Unsaved\n").unwrap();
        let refused = deliver(&project, &work, "Rename").unwrap_err().to_string();
        assert!(refused.contains("README.md"), "{refused}");
        assert_eq!(
            fs::read_to_string(project.join("README.md")).unwrap(),
            "# Unsaved\n"
        );
        commit_all(&project, "Ours").unwrap();
        let head = text(&project, &["rev-parse", "HEAD"]).unwrap();
        assert_eq!(
            deliver(&project, &work, "Rename").unwrap(),
            Delivery::Conflict {
                files: vec!["README.md".into()]
            }
        );
        assert_eq!(text(&project, &["rev-parse", "HEAD"]).unwrap(), head);
        assert_eq!(text(&project, &["status", "--porcelain"]).unwrap(), "");
    }

    #[test]
    fn a_folder_gets_history_once_and_a_used_one_is_never_taken() {
        let folder = Folder::new();
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(folder.0.join("index.html"), "<p>Hi</p>").unwrap();
        assert!(ensure_history(&folder.0).unwrap());
        assert!(!ensure_history(&folder.0).unwrap());
        // A folder the outer repository ignores or does not know gets its own.
        for name in ["build/product", "new"] {
            let inner = folder.0.join(name);
            fs::create_dir_all(&inner).unwrap();
            fs::write(inner.join("app.js"), "1").unwrap();
            assert!(ensure_history(&inner).unwrap(), "{name}");
            assert!(inner.join(".git").exists());
            assert_eq!(text(&inner, &["ls-files"]).unwrap(), ".gitignore\napp.js");
        }
        // One it records keeps the shared history.
        let part = folder.0.join("part");
        fs::create_dir_all(&part).unwrap();
        fs::write(part.join("app.js"), "1").unwrap();
        text(&folder.0, &["add", "part"]).unwrap();
        commit_all(&part, "Part").unwrap();
        assert!(!ensure_history(&part).unwrap());
        assert!(!part.join(".git").exists());
        assert!(create_project(&folder.0, "Other").is_err());
    }
}
