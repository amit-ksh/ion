//! Bringing over what was saved while the app was still called Waku.
//!
//! Everything is copied once and nothing old is changed, so an older version
//! keeps working. The databases are copied by the daemon, which can read them
//! safely while they are in use.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::identity::{DATA_DIRECTORY_NAME, EDITION, HOME_FOLDER};

pub const HOME: &str = ".waku";
pub const DATA: &str = "Waku";
pub const GIT_REFS: &str = "refs/waku/";
pub const TURN_START: &str = "Waku-Turn-Start: ";

/// Saved references, as they were and as they are now.
pub const REFERENCES: [(&str, &str); 3] = [
    ("waku-blob:", crate::blob::SCHEME),
    ("waku-attachment:", crate::attachments::ATTACHMENT_SCHEME),
    (GIT_REFS, "refs/ion/"),
];

/// Where the installed app used to save, and where it saves now.
pub fn data_folders() -> Option<(PathBuf, PathBuf)> {
    if cfg!(debug_assertions) {
        return None;
    }
    let base = dirs::data_local_dir()?;
    Some((base.join(DATA), base.join(DATA_DIRECTORY_NAME)))
}

/// Copy settings and saved files that this version does not have yet.
/// A file that cannot be copied is left out rather than stopping the app.
pub fn bring_over_files() {
    if crate::settings::debug_data().is_some() {
        return;
    }
    if let Some(home) = dirs::home_dir() {
        for name in ["settings.json", "app.json"] {
            let target = home.join(HOME_FOLDER).join(name);
            let copied = copy_new(&home.join(HOME).join(name), &target).unwrap_or(false);
            if copied && EDITION.is_some() {
                let _ = leave_phone_to_the_normal_app(&target);
            }
        }
    }
    if let Some((old, new)) = data_folders() {
        bring_over_data(&old, &new);
    }
}

fn bring_over_data(old: &Path, new: &Path) {
    // The daemon copies the task database last, so finding it means all done.
    if new.join("app.db").exists() {
        return;
    }
    for entry in fs::read_dir(old).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().contains(".db") {
            let _ = copy_new(&entry.path(), &new.join(name));
        }
    }
}

/// Phones reach the normal app on a fixed port. An edition beside it must not
/// take that port, so it starts without access from other devices.
fn leave_phone_to_the_normal_app(settings: &Path) -> io::Result<()> {
    let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(settings)?)?;
    let known = saved
        .as_object_mut()
        .is_some_and(|saved| saved.remove("daemon_exposure").is_some());
    if known {
        fs::write(settings, serde_json::to_vec_pretty(&saved)?)?;
    }
    Ok(())
}

/// Copy a file or folder unless the target exists. It appears in one step, so
/// an interrupted copy is started again instead of being taken as complete.
fn copy_new(from: &Path, to: &Path) -> io::Result<bool> {
    if !from.exists() || to.exists() {
        return Ok(false);
    }
    let folder = to.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let arriving = folder.join(format!(".{name}.{}.arriving", std::process::id()));
    let result = copy_all(from, &arriving).and_then(|()| fs::rename(&arriving, to));
    if result.is_err() {
        let _ = fs::remove_dir_all(&arriving);
        let _ = fs::remove_file(&arriving);
    }
    result.map(|()| true)
}

fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            if !entry.file_type()?.is_symlink() {
                copy_all(&entry.path(), &to.join(entry.file_name()))?;
            }
        }
        return Ok(());
    }
    if from.extension().is_some_and(|kind| kind == "json")
        && let Ok(text) = fs::read_to_string(from)
    {
        return fs::write(to, with_new_references(&text));
    }
    fs::copy(from, to).map(drop)
}

pub fn with_new_references(text: &str) -> String {
    REFERENCES
        .iter()
        .fold(text.to_owned(), |text, (old, new)| text.replace(old, new))
}

/// Task folders made before the rename stay where they are. `root` is the
/// folder for new ones, `<home>/.ion/projects`.
pub fn is_task_folder(path: &Path, root: &Path) -> bool {
    root.parent()
        .and_then(Path::parent)
        .is_some_and(|home| path.starts_with(home.join(HOME).join("projects")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_arrive_once_and_stay_where_they_were() {
        let folder = std::env::temp_dir().join(format!("ion-old-name-{}", uuid::Uuid::new_v4()));
        let (old, new) = (folder.join("Waku"), folder.join("ion"));
        fs::create_dir_all(old.join("attachments/one")).unwrap();
        fs::create_dir_all(new.join("speech")).unwrap();
        fs::write(old.join("attachments/one/a.png"), [1, 2, 3]).unwrap();
        fs::write(old.join("drafts.json"), r#"{"a":"waku-attachment:one"}"#).unwrap();
        fs::write(old.join("state.json"), "old").unwrap();
        fs::write(old.join("app.db"), "database").unwrap();
        fs::write(old.join("app.db-wal"), "log").unwrap();
        fs::write(new.join("state.json"), "newer").unwrap();

        bring_over_data(&old, &new);

        assert_eq!(
            fs::read(new.join("attachments/one/a.png")).unwrap(),
            [1, 2, 3]
        );
        assert_eq!(
            fs::read_to_string(new.join("drafts.json")).unwrap(),
            r#"{"a":"ion-attachment:one"}"#
        );
        assert_eq!(fs::read_to_string(new.join("state.json")).unwrap(), "newer");
        // Databases are the daemon's part.
        assert!(!new.join("app.db").exists() && !new.join("app.db-wal").exists());
        assert!(old.join("drafts.json").exists() && old.join("attachments/one/a.png").exists());

        // Once the database has arrived, something deleted here stays deleted.
        fs::write(new.join("app.db"), "database").unwrap();
        fs::remove_file(new.join("drafts.json")).unwrap();
        bring_over_data(&old, &new);
        assert!(!new.join("drafts.json").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_edition_leaves_the_phone_to_the_normal_app() {
        let file = std::env::temp_dir().join(format!("ion-edition-{}.json", uuid::Uuid::new_v4()));
        fs::write(
            &file,
            r#"{"theme":"dark","daemon_exposure":{"enabled":true}}"#,
        )
        .unwrap();
        leave_phone_to_the_normal_app(&file).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved, serde_json::json!({"theme": "dark"}));
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn task_folders_from_before_the_rename_are_recognized() {
        let root = Path::new("/home/me/.ion/projects");
        assert!(is_task_folder(
            Path::new("/home/me/.waku/projects/2026-10-01/chat"),
            root
        ));
        assert!(!is_task_folder(
            Path::new("/home/me/.waku/worktrees/one"),
            root
        ));
        assert!(!is_task_folder(Path::new("/home/me/dev/waku"), root));
    }
}
