//! A project's files on their way to another computer and back. What travels is
//! a snapshot without history: exactly the files Git would record, so ignored
//! ones such as `.env` stay where they are. Later errands send only what is
//! new.
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use anyhow::{Context as _, Result, ensure};
use uuid::Uuid;

fn git(folder: &Path, arguments: &[&str]) -> Result<Output> {
    crate::command_env::plain_command("git")
        .args(arguments)
        .current_dir(folder)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .context("Git could not be started")
}
fn text(folder: &Path, arguments: &[&str]) -> Result<String> {
    let output = git(folder, arguments)?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
            .trim()
            .chars()
            .take(1_000)
            .collect::<String>()
    );
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
fn reference(id: Uuid) -> String {
    format!("refs/ion/errands/{id}")
}
/// The last state another computer has, kept so that Git does not drop it.
fn known_reference(place: Uuid) -> String {
    format!("refs/ion/known/{place}")
}
/// Commit names come from another computer and end up in a command line.
pub(crate) fn check_commit(commit: &str) -> Result<()> {
    ensure!(
        matches!(commit.len(), 40 | 64) && commit.chars().all(|c| c.is_ascii_hexdigit()),
        "This is not a commit"
    );
    Ok(())
}
fn has(folder: &Path, commit: &str) -> bool {
    check_commit(commit).is_ok()
        && git(folder, &["cat-file", "-e", &format!("{commit}^{{commit}}")])
            .is_ok_and(|output| output.status.success())
}
fn tree(folder: &Path, commit: &str) -> Result<String> {
    text(folder, &["rev-parse", &format!("{commit}^{{tree}}")])
}

/// Where `folder` is inside its repository, such as `apps/web`.
pub(crate) fn place_in_repository(folder: &Path) -> Result<String> {
    Ok(text(folder, &["rev-parse", "--show-prefix"])?
        .trim_end_matches('/')
        .to_owned())
}

/// The files of `folder` as they are now, recorded or not. When nothing
/// changed since `known`, that is the answer.
pub(crate) fn snapshot(folder: &Path, known: Option<&str>) -> Result<String> {
    let known = known.filter(|commit| has(folder, commit));
    let parents: Vec<String> = known.iter().map(|commit| (*commit).to_owned()).collect();
    let commit = crate::checkpoint::capture_files(folder, &parents)?;
    match known {
        Some(known) if tree(folder, known)? == tree(folder, &commit)? => Ok(known.to_owned()),
        _ => Ok(commit),
    }
}

/// Write `commit` into one file, without what the other side has already.
pub(crate) fn pack(
    folder: &Path,
    id: Uuid,
    commit: &str,
    known: Option<&str>,
    file: &Path,
) -> Result<u64> {
    let name = reference(id);
    text(folder, &["update-ref", &name, commit])?;
    let path = file.to_str().context("This folder's name cannot be used")?;
    let without = known
        .filter(|known| has(folder, known))
        .map(|known| format!("^{known}"));
    let mut arguments = vec!["bundle", "create", "-q", path, &name];
    arguments.extend(without.as_deref());
    let packed = text(folder, &arguments);
    let _ = git(folder, &["update-ref", "-d", &name]);
    packed.context("The project's files could not be packed")?;
    Ok(std::fs::metadata(file)?.len())
}
/// Take the files out of a pack again; nothing in the folder changes yet.
pub(crate) fn unpack(repository: &Path, id: Uuid, commit: &str, file: &Path) -> Result<()> {
    check_commit(commit)?;
    let path = file.to_str().context("This folder's name cannot be used")?;
    let name = reference(id);
    text(
        repository,
        &["fetch", "-q", "--no-tags", path, &format!("+{name}:{name}")],
    )
    .context("The files arrived damaged")?;
    ensure!(
        text(repository, &["rev-parse", &name])? == commit,
        "Other files arrived than were announced"
    );
    Ok(())
}
/// Remember what another computer has, so that next time less is sent.
pub(crate) fn remember(repository: &Path, place: Uuid, id: Uuid, commit: &str) {
    let _ = git(repository, &["update-ref", &known_reference(place), commit]);
    let _ = git(repository, &["update-ref", "-d", &reference(id)]);
}
/// Keep the state an errand started from until its result is back.
pub(crate) fn hold(repository: &Path, id: Uuid, commit: &str) -> Result<()> {
    text(
        repository,
        &["update-ref", &format!("refs/ion/held/{id}"), commit],
    )?;
    Ok(())
}
pub(crate) fn release(repository: &Path, id: Uuid) {
    let _ = git(
        repository,
        &["update-ref", "-d", &format!("refs/ion/held/{id}")],
    );
}
pub(crate) fn known(repository: &Path, place: Uuid) -> Option<String> {
    text(
        repository,
        &["rev-parse", "--verify", &known_reference(place)],
    )
    .ok()
}

/// Bring what another computer changed into `folder`, unrecorded, as if the
/// agent had worked here.
pub(crate) fn apply(folder: &Path, before: &str, after: &str) -> Result<()> {
    check_commit(after)?;
    let now = crate::checkpoint::capture_files(folder, &[])?;
    ensure!(
        tree(folder, &now)? == tree(folder, before)?,
        "The files of this task changed here while the agent worked on them elsewhere. Its version is saved in this project's Git as {after}"
    );
    text(folder, &["add", "-A", "--", "."])?;
    let source = format!("--source={after}");
    text(
        folder,
        &["restore", &source, "--staged", "--worktree", "--", "."],
    )?;
    Ok(())
}

/// An empty repository that receives other computers' files.
pub(crate) fn receiving_repository(folder: &Path) -> Result<()> {
    if !folder.join(".git").exists() {
        std::fs::create_dir_all(folder)?;
        text(folder, &["init", "-q"])?;
    }
    Ok(())
}
/// A copy of the files for one agent to work in.
pub(crate) fn work_copy(repository: &Path, copy: &Path, branch: &str, commit: &str) -> Result<()> {
    check_commit(commit)?;
    let path = copy.to_str().context("This folder's name cannot be used")?;
    text(repository, &["worktree", "prune"])?;
    text(
        repository,
        &["worktree", "add", "-q", "-B", branch, path, commit],
    )?;
    Ok(())
}
pub(crate) fn remove_work_copy(repository: &Path, copy: &Path, branch: &str) {
    if let Some(path) = copy.to_str() {
        let _ = git(repository, &["worktree", "remove", "--force", path]);
    }
    let _ = std::fs::remove_dir_all(copy);
    let _ = git(repository, &["branch", "-q", "-D", branch]);
}
/// `apps/web` from another computer, never a way out of the copy.
pub(crate) fn inside(copy: &Path, folder: &str) -> Result<PathBuf> {
    ensure!(
        Path::new(folder)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
            && !folder.contains(['\\', ':']),
        "This folder is outside the project"
    );
    Ok(copy.join(folder))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("ion-errand-{}", Uuid::new_v4()));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn files_go_there_and_come_back_as_if_the_agent_worked_here() {
        let folder = Folder::new();
        let (here, there, copy) = (
            folder.0.join("here"),
            folder.0.join("there"),
            folder.0.join("copy"),
        );
        crate::delivery::create_project(&here, "Trailhead").unwrap();
        fs::write(here.join("old.txt"), "old").unwrap();
        fs::write(here.join("draft.txt"), "not recorded yet").unwrap();
        fs::write(here.join(".env"), "KEY=secret").unwrap();
        receiving_repository(&there).unwrap();
        let (id, place) = (Uuid::new_v4(), Uuid::new_v4());

        // Everything the first time.
        let first = snapshot(&here, None).unwrap();
        let bundle = folder.0.join("a.bundle");
        pack(&here, id, &first, None, &bundle).unwrap();
        unpack(&there, id, &first, &bundle).unwrap();
        work_copy(&there, &copy, "ion/a", &first).unwrap();
        assert_eq!(
            fs::read_to_string(copy.join("draft.txt")).unwrap(),
            "not recorded yet"
        );
        assert!(!copy.join(".env").exists(), "secrets stay here");

        // The agent changes, adds and removes files, and may record some.
        fs::write(copy.join("README.md"), "# Better\n").unwrap();
        crate::delivery::create_project(&folder.0.join("other"), "Other").unwrap();
        fs::write(copy.join("new.txt"), "new").unwrap();
        fs::remove_file(copy.join("old.txt")).unwrap();
        let result = snapshot(&copy, Some(&first)).unwrap();
        let back = folder.0.join("b.bundle");
        pack(&there, id, &result, Some(&first), &back).unwrap();
        unpack(&here, id, &result, &back).unwrap();
        let head = text(&here, &["rev-parse", "HEAD"]).unwrap();
        apply(&here, &first, &result).unwrap();
        assert_eq!(fs::read_to_string(here.join("new.txt")).unwrap(), "new");
        assert!(!here.join("old.txt").exists());
        assert_eq!(fs::read_to_string(here.join(".env")).unwrap(), "KEY=secret");
        assert_eq!(
            text(&here, &["rev-parse", "HEAD"]).unwrap(),
            head,
            "it is still for a person to accept"
        );

        // The next errand sends only what is new.
        remember(&here, place, id, &result);
        remember(&there, place, id, &result);
        assert_eq!(known(&there, place).as_deref(), Some(result.as_str()));
        assert_eq!(snapshot(&here, Some(&result)).unwrap(), result);
        fs::write(here.join("more.txt"), "more").unwrap();
        let second = snapshot(&here, Some(&result)).unwrap();
        let small = folder.0.join("c.bundle");
        pack(&here, id, &second, Some(&result), &small).unwrap();
        unpack(&there, id, &second, &small).unwrap();
        assert!(has(&there, &second));

        remove_work_copy(&there, &copy, "ion/a");
        assert!(!copy.exists());
    }

    #[test]
    fn files_changed_here_meanwhile_are_never_overwritten() {
        let folder = Folder::new();
        let here = folder.0.join("here");
        crate::delivery::create_project(&here, "Trailhead").unwrap();
        let before = snapshot(&here, None).unwrap();
        fs::write(here.join("README.md"), "# Theirs\n").unwrap();
        let after = snapshot(&here, Some(&before)).unwrap();
        fs::write(here.join("README.md"), "# Mine\n").unwrap();
        let refused = apply(&here, &before, &after).unwrap_err().to_string();
        assert!(refused.contains("changed here"), "{refused}");
        assert_eq!(
            fs::read_to_string(here.join("README.md")).unwrap(),
            "# Mine\n"
        );
    }

    #[test]
    fn a_project_inside_a_larger_repository_keeps_its_place() {
        let folder = Folder::new();
        let here = folder.0.join("here");
        crate::delivery::create_project(&here, "Suite").unwrap();
        fs::create_dir_all(here.join("apps/web")).unwrap();
        fs::write(here.join("apps/web/index.html"), "hi").unwrap();
        let place = place_in_repository(&here.join("apps/web")).unwrap();
        assert_eq!(place, "apps/web");
        assert_eq!(place_in_repository(&here).unwrap(), "");
        assert!(inside(&here, &place).unwrap().is_dir());
        for outside in ["../x", "/etc", "a/../../b", "C:\\x", "..\\x"] {
            assert!(inside(&here, outside).is_err(), "{outside}");
        }
        assert!(check_commit("--upload-pack=x").is_err());
    }
}
