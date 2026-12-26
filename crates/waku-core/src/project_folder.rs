//! A project folder on the daemon's own computer, for a window that cannot
//! browse its files: a folder that is there, or a repository to clone.
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use waku_protocol::ProjectOrigin;

/// Cloned projects go here, inside the home folder.
const FOLDER: &str = "ion-projects";

/// Returns the folder, cloning it first when `source` is a Git address.
pub(crate) fn prepare(source: &str) -> Result<PathBuf> {
    let home = dirs::home_dir().context("This computer has no home folder")?;
    prepare_in(source, &home)
}
/// Makes a new project folder and returns it.
pub(crate) fn create(name: &str) -> Result<PathBuf> {
    let home = dirs::home_dir().context("This computer has no home folder")?;
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_end_matches('-').chars().take(60).collect();
    ensure!(!slug.is_empty(), "Give the project a name");
    let folder = home.join(FOLDER).join(slug);
    crate::delivery::create_project(&folder, name)?;
    Ok(folder)
}
fn prepare_in(source: &str, home: &Path) -> Result<PathBuf> {
    let source = source.trim();
    ensure!(!source.is_empty(), "Enter a folder or a Git address");
    if let Some(name) = repository_name(source)? {
        return clone(source, &home.join(FOLDER), &name);
    }
    let path = match source.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with(['/', '\\']) => home.join(&rest[1..]),
        _ => PathBuf::from(source),
    };
    ensure!(
        path.is_absolute(),
        "Enter the whole path, such as ~/code/app"
    );
    ensure!(path.is_dir(), "There is no folder at {}", path.display());
    Ok(path)
}
/// The folder name for a Git address; `None` when it is an ordinary path.
/// Only `https` and `ssh` are accepted: other transports can run programs.
fn repository_name(source: &str) -> Result<Option<String>> {
    let rest = if let Some(rest) = source
        .strip_prefix("https://")
        .or_else(|| source.strip_prefix("ssh://"))
    {
        rest
    } else if source.contains("://") || source.contains("::") {
        bail!("Use a Git address that starts with https:// or ssh://");
    } else {
        // `git@host:owner/name`, but not `C:\folder`.
        match source.split_once(':') {
            Some((host, path)) if host.contains('@') && !host.contains(['/', '\\']) => path,
            _ => return Ok(None),
        }
    };
    ensure!(
        !source.starts_with('-') && !rest.starts_with('-') && !source.contains(char::is_whitespace),
        "This Git address is not valid"
    );
    let name = rest
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    let name = name.strip_suffix(".git").unwrap_or(name);
    ensure!(
        rest.contains('/')
            && !name.is_empty()
            && !name.starts_with('.')
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')),
        "This Git address names no repository"
    );
    Ok(Some(name.to_owned()))
}
/// The project's own agency, or the one that ships with Ion.
pub(crate) fn agency_plan(project: &Path) -> Result<waku_protocol::agency::Blueprint> {
    use waku_protocol::agency::{AGENCY_FILE, Blueprint, MAX_AGENCY_FILE};
    let file = project.join(AGENCY_FILE);
    let Ok(metadata) = std::fs::symlink_metadata(&file) else {
        return Ok(Blueprint::shipped());
    };
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_AGENCY_FILE,
        "{AGENCY_FILE} has to be an ordinary file of at most 256 KiB"
    );
    Blueprint::parse(&std::fs::read_to_string(&file)?)
        .map_err(|error| anyhow::anyhow!("{AGENCY_FILE}: {error}"))
}
/// The Git address another computer can clone `project` from.
pub(crate) fn origin(project: &Path) -> Option<ProjectOrigin> {
    let git = |args: &[&str]| {
        let output = crate::command_env::plain_command("git")
            .args(args)
            .current_dir(project)
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let address = without_login(&git(&["remote", "get-url", "origin"])?);
    // Anything `prepare` would not clone is no use to another computer.
    repository_name(&address).ok().flatten()?;
    // Commits no remote branch has, or files Git has not recorded.
    let ahead = git(&["rev-list", "--max-count=1", "HEAD", "--not", "--remotes"]);
    let changed = git(&["status", "--porcelain"]);
    let clean = |answer: Option<String>| answer.is_some_and(|text| text.is_empty());
    Some(ProjectOrigin {
        address,
        unshared: !(clean(ahead) && clean(changed)),
    })
}
/// People save tokens inside `https` addresses, and a sign-in never leaves its
/// computer. An `ssh` address keeps its user name, which is not a secret.
fn without_login(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.to_owned();
    };
    let end = rest.find('/').unwrap_or(rest.len());
    let Some((login, _)) = rest[..end].rsplit_once('@') else {
        return address.to_owned();
    };
    let after = &rest[login.len() + 1..];
    match login.split(':').next() {
        Some(user) if scheme == "ssh" && !user.is_empty() => format!("{scheme}://{user}@{after}"),
        _ => format!("{scheme}://{after}"),
    }
}
fn clone(address: &str, folder: &Path, name: &str) -> Result<PathBuf> {
    let target = folder.join(name);
    if target.exists() {
        let origin = crate::command_env::plain_command("git")
            .args(["remote", "get-url", "origin"])
            .current_dir(&target)
            .output()?;
        ensure!(
            String::from_utf8_lossy(&origin.stdout).trim() == address,
            "{} is already used by something else",
            target.display()
        );
        return Ok(target);
    }
    std::fs::create_dir_all(folder)?;
    let output = crate::command_env::plain_command("git")
        .args(["clone", "--quiet", "--", address])
        .arg(&target)
        // Nobody can answer a question here; fail and say why.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes")
        .stdin(std::process::Stdio::null())
        .output()
        .context("Git is not installed on this computer")?;
    ensure!(
        output.status.success(),
        "Git could not clone it. This computer needs its own access to the repository: {}",
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("no reason given")
            .trim()
    );
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_git_addresses_are_cloned() {
        for (address, name) in [
            ("https://github.com/owner/app.git", "app"),
            ("https://example.com/group/sub/my-app/", "my-app"),
            ("ssh://git@host:2222/owner/app", "app"),
            ("git@github.com:owner/app.git", "app"),
        ] {
            assert_eq!(repository_name(address).unwrap().as_deref(), Some(name));
        }
        for path in ["/srv/app", "~/code/app", r"C:\code\app", "code/app"] {
            assert_eq!(repository_name(path).unwrap(), None, "{path}");
        }
        for address in [
            "ext::sh -c reboot",
            "file:///etc",
            "http://example.com/owner/app",
            "https://-host/owner/app",
            "git@host:-u/app",
            "https://example.com/owner/..",
            "https://example.com",
            "https://example.com/a b/app",
        ] {
            assert!(repository_name(address).is_err(), "{address}");
        }
    }

    #[test]
    fn a_shared_address_never_carries_a_login() {
        for (saved, shared) in [
            (
                "https://me:secret@example.com/me/app.git",
                "https://example.com/me/app.git",
            ),
            (
                "https://token@example.com/me/app",
                "https://example.com/me/app",
            ),
            (
                "https://a:p@ss@example.com/me/app",
                "https://example.com/me/app",
            ),
            (
                "ssh://git:pw@example.com:22/me/app",
                "ssh://git@example.com:22/me/app",
            ),
            ("git@example.com:me/app.git", "git@example.com:me/app.git"),
            ("https://example.com/@me/app", "https://example.com/@me/app"),
        ] {
            assert_eq!(without_login(saved), shared);
        }
    }

    #[test]
    fn a_project_says_where_its_code_is_and_whether_all_of_it_is_there() {
        let folder = std::env::temp_dir().join(format!("ion-origin-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let git = |args: &[&str]| {
            let done = crate::command_env::plain_command("git")
                .args(["-c", "user.name=Ion", "-c", "user.email=ion@localhost"])
                .args(args)
                .current_dir(&folder)
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        assert_eq!(origin(&folder), None);
        git(&["init", "--quiet"]);
        assert_eq!(origin(&folder), None);
        git(&[
            "remote",
            "add",
            "origin",
            "https://me:key@example.com/me/app",
        ]);
        git(&["commit", "--quiet", "--allow-empty", "-m", "First"]);
        let found = origin(&folder).unwrap();
        assert_eq!(found.address, "https://example.com/me/app");
        assert!(found.unshared);
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        assert!(!origin(&folder).unwrap().unshared);
        std::fs::write(folder.join("new.txt"), "new").unwrap();
        assert!(origin(&folder).unwrap().unshared);
        // Another computer could not reach a folder on this one.
        git(&["remote", "set-url", "origin", "/srv/app.git"]);
        assert_eq!(origin(&folder), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_must_exist_and_home_is_understood() {
        let home = std::env::temp_dir().join(format!("ion-folder-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(home.join("code/app")).unwrap();
        let found = prepare_in(" ~/code/app ", &home).unwrap();
        assert_eq!(found, home.join("code/app"));
        assert!(prepare_in("~/missing", &home).is_err());
        assert!(prepare_in("code/app", &home).is_err());
        // A clone never lands in a folder that holds something else.
        std::fs::create_dir_all(home.join(FOLDER).join("app")).unwrap();
        let error = prepare_in("https://127.0.0.1:1/owner/app", &home).unwrap_err();
        assert!(error.to_string().contains("already used"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
