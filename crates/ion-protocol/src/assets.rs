//! What a project looks and sounds like: the images, video, audio, 3D files and
//! pages in its folder. Ion lists them where they are and keeps no copies.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AssetKind {
    Image,
    Video,
    Audio,
    Model,
    Page,
}

impl AssetKind {
    pub fn of(name: &str) -> Option<Self> {
        let (stem, extension) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        Some(match extension.to_ascii_lowercase().as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" => Self::Image,
            "mp4" | "webm" | "mov" | "mkv" => Self::Video,
            "mp3" | "wav" | "ogg" | "m4a" | "flac" => Self::Audio,
            "glb" | "gltf" | "obj" | "fbx" | "stl" | "usdz" | "blend" => Self::Model,
            "html" | "htm" => Self::Page,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectAsset {
    /// Inside the project, always with forward slashes.
    pub path: String,
    pub kind: AssetKind,
    pub bytes: u64,
    /// Seconds since 1970; also tells a changed file from the one last shown.
    pub modified_at: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_follow_the_extension_and_nothing_else() {
        assert_eq!(AssetKind::of("Hero.PNG"), Some(AssetKind::Image));
        assert_eq!(AssetKind::of("a.b.mp4"), Some(AssetKind::Video));
        assert_eq!(AssetKind::of("scene.glb"), Some(AssetKind::Model));
        for name in ["png", ".png", "main.rs", "notes.md", "secrets.env"] {
            assert_eq!(AssetKind::of(name), None, "{name}");
        }
    }
}
