//! Drafts in the project's `marketing/` folder. A draft starts with where it
//! goes; everything after that is the text.
use sha2::{Digest as _, Sha256};

use super::*;

const MAX_FILES: usize = 300;
const MAX_DRAFT: u64 = 64 * 1024;
const MAX_DEPTH: usize = 4;
const MAX_IMAGE: u64 = 8 * 1024 * 1024;

/// A draft, or nothing when the file is about something else.
fn read(text: &str, file: String) -> Option<Post> {
    let (mut to, mut title, mut when, mut image) = (Vec::new(), None, None, None);
    let text = text.replace("\r\n", "\n");
    let body = crate::frontmatter::parse_frontmatter_fields(&text, |key, value| {
        match key.to_ascii_lowercase().as_str() {
            "to" => {
                for name in value.trim_matches(['[', ']']).split([',', ';']) {
                    if let Some(channel) = Channel::named(name)
                        && !to.contains(&channel)
                    {
                        to.push(channel);
                    }
                }
            }
            "title" => title = Some(value),
            "when" => when = Some(value),
            "image" => image = Some(value),
            _ => {}
        }
    });
    let body = body.trim();
    (!to.is_empty() && !body.is_empty()).then(|| Post {
        file,
        sha256: format!("{:x}", Sha256::digest(text.as_bytes())),
        title,
        text: body.to_owned(),
        to,
        when,
        image,
        sent: Vec::new(),
    })
}

/// Every draft of a project, the next one first. Links are not followed.
pub(super) fn find(project: &Path) -> Vec<Post> {
    let mut posts = Vec::new();
    let mut folders = vec![(project.join(POST_FOLDER), 0)];
    let mut seen = 0;
    while let Some((folder, depth)) = folders.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            seen += 1;
            if seen > MAX_FILES {
                return posts;
            }
            let (Ok(kind), path) = (entry.file_type(), entry.path()) else {
                continue;
            };
            if kind.is_dir() && depth < MAX_DEPTH {
                folders.push((path, depth + 1));
                continue;
            }
            let draft = kind.is_file()
                && path
                    .extension()
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("md"))
                && entry.metadata().is_ok_and(|data| data.len() <= MAX_DRAFT);
            if draft
                && let Ok(text) = std::fs::read_to_string(&path)
                && let Ok(file) = path.strip_prefix(project)
            {
                posts.extend(read(&text, file.to_string_lossy().replace('\\', "/")));
            }
        }
    }
    // Written days sort as text; drafts without one come last.
    posts.sort_by(|a, b| {
        let key = |post: &Post| (post.when.is_none(), post.when.clone(), post.file.clone());
        key(a).cmp(&key(b))
    });
    posts
}

/// A picture named by a draft: from the draft's folder or the project's.
/// Nothing outside the project is ever uploaded.
pub(super) fn image(project: &Path, draft: &str, name: &str) -> Result<(Vec<u8>, &'static str)> {
    let project = std::fs::canonicalize(project)?;
    let beside = project.join(draft).parent().map(|folder| folder.join(name));
    let path = [beside, Some(project.join(name))]
        .into_iter()
        .flatten()
        .find_map(|path| std::fs::canonicalize(path).ok())
        .filter(|path| path.starts_with(&project))
        .with_context(|| format!("The picture {name} is not in this project"))?;
    let kind = match path
        .extension()
        .and_then(|kind| kind.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => bail!("Use a PNG, JPEG, WebP or GIF picture"),
    };
    ensure!(
        std::fs::metadata(&path)?.len() <= MAX_IMAGE,
        "The picture {name} is larger than 8 MB"
    );
    Ok((std::fs::read(&path)?, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_names_its_channels_and_other_notes_are_left_alone() {
        let post = read(
            "---\nto: bluesky, Hacker News, bluesky, fax\ntitle: Offline maps\nwhen: 2027-01-12\n---\n\nMaps now work without a signal.\n",
            "marketing/a.md".into(),
        )
        .unwrap();
        assert_eq!(post.to, [Channel::Bluesky, Channel::HackerNews]);
        assert_eq!(post.text, "Maps now work without a signal.");
        assert_eq!(post.title.as_deref(), Some("Offline maps"));
        assert_eq!(post.when.as_deref(), Some("2027-01-12"));
        assert!(read("# Plan\nPost on Bluesky", "marketing/plan.md".into()).is_none());
        assert!(read("---\nto: x\n---\n", "marketing/empty.md".into()).is_none());
        let list = read("---\nto: [x, reddit]\n---\nHi", "a.md".into()).unwrap();
        assert_eq!(list.to, [Channel::X, Channel::Reddit]);
    }

    #[test]
    fn drafts_come_in_the_order_they_are_due_and_pictures_stay_inside() {
        let folder = fixture_folder();
        let posts = folder.join("marketing/posts");
        std::fs::create_dir_all(&posts).unwrap();
        let write = |name: &str, when: &str| {
            std::fs::write(posts.join(name), format!("---\nto: x\n{when}---\n{name}\n")).unwrap();
        };
        write("a.md", "");
        write("b.md", "when: 2027-02-01\n");
        write("c.md", "when: 2027-01-01\n");
        let found: Vec<_> = find(&folder).into_iter().map(|post| post.text).collect();
        assert_eq!(found, ["c.md", "b.md", "a.md"]);
        std::fs::write(posts.join("map.png"), "png").unwrap();
        std::fs::write(folder.with_extension("png"), "secret").unwrap();
        let (bytes, kind) = image(&folder, "marketing/posts/a.md", "map.png").unwrap();
        assert_eq!((bytes.as_slice(), kind), (&b"png"[..], "image/png"));
        let outside = format!("../{}.png", folder.file_name().unwrap().to_str().unwrap());
        assert!(image(&folder, "marketing/posts/a.md", &outside).is_err());
        std::fs::remove_file(folder.with_extension("png")).unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
