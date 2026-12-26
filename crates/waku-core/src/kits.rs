//! Which kits a project has, and which of their programs this computer lacks.
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use waku_protocol::kits::{KIT_FOLDER, Kit, KitEntry, MAX_KIT_FILE, shipped};

/// A project adds its own on top of what ships with Ion.
const MAX_KITS: usize = 20;

fn read(path: &Path) -> Result<Kit, String> {
    let unreadable = "A kit is an ordinary file of at most 64 KiB";
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_KIT_FILE {
        return Err(unreadable.into());
    }
    Kit::parse(&fs::read_to_string(path).map_err(|error| error.to_string())?)
}

/// The project's own kits. A folder that leads out of the project is ignored:
/// opening a project must not read files elsewhere.
fn in_project(project: &Path) -> Vec<KitEntry> {
    let folder = project.join(KIT_FOLDER);
    let inside = fs::canonicalize(&folder)
        .ok()
        .zip(fs::canonicalize(project).ok())
        .is_some_and(|(folder, project)| folder.starts_with(project));
    if !inside {
        return Vec::new();
    }
    let mut names: Vec<String> = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.to_ascii_lowercase().ends_with(".json"))
        .collect();
    names.sort_unstable();
    names.truncate(MAX_KITS);
    names
        .into_iter()
        .map(|file| {
            let (kit, error) = match read(&folder.join(&file)) {
                Ok(kit) => (kit, None),
                Err(error) => (
                    Kit {
                        name: file.clone(),
                        ..Default::default()
                    },
                    Some(error),
                ),
            };
            KitEntry {
                kit,
                file: Some(file),
                missing: Vec::new(),
                error,
            }
        })
        .collect()
}

/// The project's kits first, then Ion's. One with the same name replaces it.
pub(crate) fn kits(project: Option<&Path>, has: impl Fn(&str) -> bool) -> Vec<KitEntry> {
    let mut entries = project.map(in_project).unwrap_or_default();
    for kit in shipped() {
        let replaced = entries
            .iter()
            .any(|entry| entry.error.is_none() && entry.kit.name.eq_ignore_ascii_case(&kit.name));
        if !replaced {
            entries.push(KitEntry {
                kit,
                file: None,
                missing: Vec::new(),
                error: None,
            });
        }
    }
    let mut found = HashMap::<String, bool>::new();
    for entry in &mut entries {
        for tool in &entry.kit.tools {
            let here = *found
                .entry(tool.command.clone())
                .or_insert_with(|| has(&tool.command));
            if !here {
                entry.missing.push(tool.command.clone());
            }
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_adds_and_replaces_kits_and_a_broken_file_is_named() {
        let project = std::env::temp_dir().join(format!("ion-kits-{}", uuid::Uuid::new_v4()));
        let folder = project.join(KIT_FOLDER);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("games.json"),
            r#"{"name":"Games","tools":[{"name":"Godot","command":"godot"}],"jobs":[{"title":"Make a level","ask":"Make [level]"}]}"#,
        )
        .unwrap();
        fs::write(
            folder.join("video.json"),
            r#"{"name":"video","about":"Ours","jobs":[{"title":"Cut","ask":"Cut it"}]}"#,
        )
        .unwrap();
        fs::write(folder.join("broken.json"), "{").unwrap();
        fs::write(folder.join("notes.txt"), "not a kit").unwrap();

        let found = kits(Some(&project), |command| command == "node");
        let names: Vec<_> = found.iter().map(|entry| entry.kit.name.as_str()).collect();
        assert_eq!(names[..3], ["broken.json", "Games", "video"]);
        assert!(found[0].error.is_some() && found[1].error.is_none());
        assert_eq!(found[1].missing, ["godot"]);
        assert_eq!(
            names
                .iter()
                .filter(|name| name.eq_ignore_ascii_case("video"))
                .count(),
            1
        );
        assert_eq!(found.len(), 3 + shipped().len() - 1);
        fs::remove_dir_all(&project).unwrap();

        let shipped_only = kits(None, |command| command == "node");
        let video = shipped_only
            .iter()
            .find(|entry| entry.kit.name == "Video")
            .unwrap();
        assert_eq!(video.missing, ["ffmpeg", "whisper", "bloodshot"]);
    }
}
