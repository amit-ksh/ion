//! Finds a project's media where it is, and reads one file of it at a time.
use std::collections::BinaryHeap;
use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context as _, Result, ensure};
use waku_protocol::assets::{AssetKind, ProjectAsset};

/// The newest files a listing returns.
const MAX_ASSETS: usize = 600;
/// Files and folders one listing looks at, so a huge folder stays quick.
const MAX_ENTRIES: usize = 60_000;
const MAX_DEPTH: usize = 12;
/// The largest file that is read for a preview.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Folders of dependencies and build output. `out` and `renders` are missing on
/// purpose: that is where video and 3D tools put their results.
const SKIP: [&str; 9] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "venv",
    "__pycache__",
    "Library",
    "Pods",
];

/// The project's media, newest first, and whether there was more than that.
pub(crate) fn list(root: &Path) -> (Vec<ProjectAsset>, bool) {
    // The oldest of the newest is on top, ready to make room.
    let mut newest = BinaryHeap::new();
    let mut more = false;
    let mut seen = 0;
    let mut folders = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((folder, prefix, depth)) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                folders.clear();
                more = true;
                break;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            // Links are not followed: they may lead out of the project.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if kind.is_dir() {
                if depth < MAX_DEPTH && !SKIP.contains(&name.as_str()) {
                    folders.push((entry.path(), path, depth + 1));
                }
                continue;
            }
            let Some(kind) = kind.is_file().then(|| AssetKind::of(&name)).flatten() else {
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |age| age.as_secs());
            newest.push(std::cmp::Reverse((modified, path, kind, metadata.len())));
            if newest.len() > MAX_ASSETS {
                newest.pop();
                more = true;
            }
        }
    }
    let assets = newest
        .into_sorted_vec()
        .into_iter()
        .map(
            |std::cmp::Reverse((modified_at, path, kind, bytes))| ProjectAsset {
                path,
                kind,
                bytes,
                modified_at,
            },
        )
        .collect();
    (assets, more)
}

/// The bytes of one listed file. Only media inside the project can be read.
pub(crate) fn read(root: &Path, path: &str) -> Result<Vec<u8>> {
    let relative = PathBuf::from(path);
    ensure!(
        AssetKind::of(path).is_some()
            && relative
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "That is not an asset of this project"
    );
    let root = fs::canonicalize(root).context("The project folder could not be opened")?;
    let file = fs::canonicalize(root.join(relative)).context("That file is no longer there")?;
    ensure!(
        file.starts_with(&root),
        "That is not an asset of this project"
    );
    let size = fs::metadata(&file)?.len();
    ensure!(
        size <= MAX_BYTES,
        "That file is too large to preview here. Open it in its own app."
    );
    let mut bytes = Vec::with_capacity(size as usize);
    fs::File::open(&file)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "That file is still growing"
    );
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> PathBuf {
        let root = std::env::temp_dir().join(format!("ion-assets-{}", uuid::Uuid::new_v4()));
        for (path, bytes) in [
            ("hero.png", "image"),
            ("out/launch.mp4", "video"),
            ("docs/index.html", "page"),
            ("src/main.rs", "code"),
            ("node_modules/pkg/logo.svg", "theirs"),
            (".cache/old.png", "hidden"),
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, bytes).unwrap();
        }
        root
    }

    #[test]
    fn a_listing_holds_the_projects_own_media() {
        let root = project();
        let old = fs::File::options()
            .write(true)
            .open(root.join("hero.png"))
            .unwrap();
        old.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_000))
            .unwrap();
        let (assets, more) = list(&root);
        assert!(!more);
        let mut paths: Vec<_> = assets.iter().map(|asset| asset.path.as_str()).collect();
        assert_eq!(paths.last(), Some(&"hero.png"), "the oldest comes last");
        paths.sort();
        assert_eq!(paths, ["docs/index.html", "hero.png", "out/launch.mp4"]);
        let video = assets.iter().find(|a| a.path.ends_with("mp4")).unwrap();
        assert_eq!((video.kind, video.bytes), (AssetKind::Video, 5));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_media_inside_the_project_can_be_read() {
        let root = project();
        let outside = root.with_extension("png");
        fs::write(&outside, "private").unwrap();
        assert_eq!(read(&root, "hero.png").unwrap(), b"image");
        let name = outside.file_name().unwrap().to_str().unwrap();
        for path in [
            "src/main.rs".to_owned(),
            "missing.png".to_owned(),
            format!("../{name}"),
            outside.to_str().unwrap().to_owned(),
        ] {
            assert!(read(&root, &path).is_err(), "{path}");
        }
        fs::remove_file(outside).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
