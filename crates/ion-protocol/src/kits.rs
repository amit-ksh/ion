//! Kits: one kind of work each, such as video or marketing. A kit names the
//! jobs people start from it, how an agent should go about them, and the
//! programs they need. Ion ships some; a project adds its own as
//! `.ion/kits/*.json`, so a new kind of work needs a file and no release.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const KIT_FOLDER: &str = ".ion/kits";
pub const MAX_KIT_FILE: u64 = 64 * 1024;
/// Enough for a menu that can still be read at a glance.
const MAX_JOBS: usize = 12;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Kit {
    pub name: String,
    /// One line for people choosing between kits.
    #[serde(default)]
    pub about: String,
    /// How to do this kind of work well. Sent with every job, in plain sight.
    #[serde(default)]
    pub guide: Vec<String>,
    #[serde(default)]
    pub tools: Vec<KitTool>,
    pub jobs: Vec<KitJob>,
}
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KitTool {
    pub name: String,
    /// The command that has to be on this computer.
    pub command: String,
    /// What it is for, so a person can decide whether they want it.
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub install: Installs,
}
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Installs {
    #[serde(default)]
    pub windows: String,
    #[serde(default)]
    pub macos: String,
    #[serde(default)]
    pub linux: String,
}
impl Installs {
    /// The command for a computer, by its [`std::env::consts::OS`] name.
    pub fn on(&self, system: &str) -> Option<&str> {
        let command = match system {
            "windows" => &self.windows,
            "macos" => &self.macos,
            _ => &self.linux,
        };
        (!command.is_empty()).then_some(command)
    }
}
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KitJob {
    pub title: String,
    /// What the message box is filled with. People finish it before sending,
    /// so what only they know stands in [square brackets].
    pub ask: String,
    /// Commands of the tools this job needs; all of the kit's when empty.
    #[serde(default)]
    pub needs: Vec<String>,
}

/// A kit as it stands on one computer.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct KitEntry {
    pub kit: Kit,
    /// The project file it comes from; none for the ones that ship with Ion.
    pub file: Option<String>,
    /// Commands of its tools that this computer does not have.
    pub missing: Vec<String>,
    /// Why the file could not be read. The kit then only has a name.
    pub error: Option<String>,
}

impl Kit {
    pub fn parse(text: &str) -> Result<Self, String> {
        let kit: Self = serde_json::from_str(text)
            .map_err(|error| format!("This is not a kit file: {error}"))?;
        if kit.name.trim().is_empty() {
            return Err("A kit needs a name".into());
        }
        if kit.jobs.is_empty() || kit.jobs.len() > MAX_JOBS {
            return Err(format!("A kit has 1 to {MAX_JOBS} jobs"));
        }
        for command in kit.jobs.iter().flat_map(|job| &job.needs) {
            if !kit.tools.iter().any(|tool| tool.command == *command) {
                return Err(format!("“{command}” is needed but is not one of the tools"));
            }
        }
        Ok(kit)
    }
}

impl KitEntry {
    /// The message for a job: what is asked, how to go about it, and which
    /// programs still have to be installed. Nothing is installed by Ion; the
    /// agent asks first, as with any other command.
    pub fn message(&self, job: &KitJob, system: &str) -> String {
        let mut text = job.ask.trim().to_owned();
        if !self.kit.guide.is_empty() {
            text += "\n\nHow to work:";
            for line in &self.kit.guide {
                text += &format!("\n- {line}");
            }
        }
        let missing = self.kit.tools.iter().filter(|tool| {
            self.missing.contains(&tool.command)
                && (job.needs.is_empty() || job.needs.contains(&tool.command))
        });
        for (index, tool) in missing.enumerate() {
            if index == 0 {
                text += "\n\nNot on this computer yet. Ask me before you install anything:";
            }
            text += &format!("\n- {}", tool.name);
            if !tool.why.is_empty() {
                text += &format!(", {}", tool.why);
            }
            if let Some(command) = tool.install.on(system) {
                text += &format!(" (`{command}`)");
            }
        }
        text
    }
}

/// The kits that ship with Ion, in the order a product is made: from the
/// first line of code to the numbers after launch.
pub fn shipped() -> Vec<Kit> {
    [
        include_str!("kits/build.json"),
        include_str!("kits/design.json"),
        include_str!("kits/video.json"),
        include_str!("kits/marketing.json"),
        include_str!("kits/launch.json"),
        include_str!("kits/automate.json"),
        include_str!("kits/track.json"),
    ]
    .into_iter()
    .filter_map(|text| Kit::parse(text).ok())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_kit_is_complete() {
        let kits = shipped();
        let names: Vec<_> = kits.iter().map(|kit| kit.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Build",
                "Design",
                "Video",
                "Marketing",
                "Launch",
                "Automate",
                "Track"
            ]
        );
        for kit in &kits {
            assert!(
                !kit.about.is_empty() && !kit.guide.is_empty(),
                "{}",
                kit.name
            );
            for tool in &kit.tools {
                for system in ["windows", "macos", "linux"] {
                    assert!(tool.install.on(system).is_some(), "{} {system}", tool.name);
                }
            }
            for job in &kit.jobs {
                assert!(!job.ask.is_empty(), "{}: {}", kit.name, job.title);
            }
        }
    }

    #[test]
    fn a_job_names_only_the_programs_it_needs_and_this_computer_lacks() {
        let kit = Kit::parse(
            r#"{"name":"Clips","guide":["Keep the originals"],
            "tools":[{"name":"FFmpeg","command":"ffmpeg","why":"cuts video","install":{"linux":"apt install ffmpeg"}},
                     {"name":"Whisper","command":"whisper"}],
            "jobs":[{"title":"Cut","ask":"Cut [file]","needs":["ffmpeg"]},{"title":"Caption","ask":"Caption [file]"}]}"#,
        )
        .unwrap();
        let mut entry = KitEntry {
            kit,
            file: None,
            missing: vec!["ffmpeg".into(), "whisper".into()],
            error: None,
        };
        let cut = entry.message(&entry.kit.jobs[0], "linux");
        assert_eq!(
            cut,
            "Cut [file]\n\nHow to work:\n- Keep the originals\n\nNot on this computer yet. Ask me before you install anything:\n- FFmpeg, cuts video (`apt install ffmpeg`)"
        );
        // No known way to install it here: it is still named.
        let caption = entry.message(&entry.kit.jobs[1], "windows");
        assert!(caption.contains("\n- FFmpeg, cuts video\n- Whisper"));
        entry.missing.clear();
        assert!(
            !entry
                .message(&entry.kit.jobs[0], "linux")
                .contains("install")
        );
    }

    #[test]
    fn a_file_that_cannot_work_says_why() {
        assert!(Kit::parse("{}").unwrap_err().contains("not a kit file"));
        assert!(
            Kit::parse(r#"{"name":"A","jobs":[]}"#)
                .unwrap_err()
                .contains("1 to 12")
        );
        let unknown = r#"{"name":"A","jobs":[{"title":"x","ask":"y","needs":["blender"]}]}"#;
        assert!(Kit::parse(unknown).unwrap_err().contains("blender"));
    }
}
