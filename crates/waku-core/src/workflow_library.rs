//! Workflows from outside the saved library: files in a project, the loops
//! that come with Ion, and drafts written by an installed agent.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use uuid::Uuid;
use waku_protocol::control::{AgentProfile, ControlRecord, ControlSnapshot, Team, Workflow};
use waku_protocol::model::ProviderKind;
use waku_protocol::workflow_files::{
    MAX_WORKFLOW_FILE, WORKFLOW_FOLDER, WorkflowFile, WorkflowFileEntry, WorkflowOrigin, templates,
};

use crate::control::ControlStore;

const DRAFT_TIMEOUT: Duration = Duration::from_secs(240);
const MAX_FILES: usize = 100;

/// The harness and model that new agents from a file start with.
#[derive(Clone, Debug)]
pub(crate) struct AgentDefaults {
    pub provider: ProviderKind,
    pub account_id: Option<Uuid>,
    pub model: Option<String>,
}

/// What this project calls "run the tests" and "build".
fn project_commands(project: &Path) -> (String, String) {
    let has = |name: &str| project.join(name).is_file();
    if has("package.json") {
        let run = if has("bun.lock") || has("bun.lockb") {
            "bun"
        } else if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("yarn.lock") {
            "yarn"
        } else {
            "npm"
        };
        return (format!("{run} run test"), format!("{run} run build"));
    }
    for (file, test, build) in [
        ("Cargo.toml", "cargo test", "cargo build"),
        ("go.mod", "go test ./...", "go build ./..."),
        (
            "pyproject.toml",
            "python -m pytest",
            "python -m compileall -q .",
        ),
        (
            "requirements.txt",
            "python -m pytest",
            "python -m compileall -q .",
        ),
        ("Gemfile", "bundle exec rake test", "bundle exec rake"),
        ("Makefile", "make test", "make"),
    ] {
        if has(file) {
            return (test.into(), build.into());
        }
    }
    ("npm run test".into(), "npm run build".into())
}

/// The project's workflow folder, never one that leads out of the project.
fn folder(project: &Path) -> Result<Option<PathBuf>> {
    let folder = project.join(WORKFLOW_FOLDER);
    if !folder.is_dir() {
        return Ok(None);
    }
    let inside = fs::canonicalize(&folder)?;
    ensure!(
        inside.starts_with(fs::canonicalize(project)?),
        "{WORKFLOW_FOLDER} leads to a folder outside this project"
    );
    Ok(Some(folder))
}
fn read_file(path: &Path) -> Result<WorkflowFile> {
    let metadata = fs::symlink_metadata(path).context("This workflow file was removed")?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_WORKFLOW_FILE,
        "A workflow is an ordinary file of at most 256 KiB"
    );
    WorkflowFile::parse(&fs::read_to_string(path)?).map_err(anyhow::Error::msg)
}
pub(crate) fn files(project: &Path) -> Result<Vec<WorkflowFileEntry>> {
    let Some(folder) = folder(project)? else {
        return Ok(Vec::new());
    };
    let mut names: Vec<String> = fs::read_dir(folder.as_path())?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.to_ascii_lowercase().ends_with(".json"))
        .collect();
    names.sort_unstable();
    names.truncate(MAX_FILES);
    Ok(names
        .into_iter()
        .map(|file| match read_file(&folder.join(&file)) {
            Ok(workflow) => WorkflowFileEntry {
                name: workflow.name,
                about: workflow.about,
                file,
                error: None,
            },
            Err(error) => WorkflowFileEntry {
                name: file.clone(),
                about: String::new(),
                file,
                error: Some(format!("{error:#}")),
            },
        })
        .collect())
}
fn file_name(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_end_matches('-').chars().take(60).collect();
    format!("{}.json", if slug.is_empty() { "workflow" } else { &slug })
}
/// Write a saved workflow into its project. The same name replaces its earlier
/// export, and Git shows the difference.
pub(crate) fn export(project: &Path, snapshot: &ControlSnapshot, id: Uuid) -> Result<String> {
    let (agents, teams) = people(snapshot);
    let workflow = snapshot
        .records
        .iter()
        .find_map(|record| match record {
            ControlRecord::Workflow(workflow) if workflow.id == id => Some(workflow),
            _ => None,
        })
        .context("Save this workflow before exporting it")?;
    let name = file_name(&workflow.name);
    let mut file = WorkflowFile::from_workflow(workflow, &agents, &teams);
    if folder(project)?.is_none() {
        fs::create_dir_all(project.join(WORKFLOW_FOLDER))
            .with_context(|| format!("Could not create {WORKFLOW_FOLDER}"))?;
    }
    let folder = folder(project)?.context("The workflow folder is unavailable")?;
    let path = folder.join(&name);
    if path.exists() {
        // Keep the description people wrote in the file; Ion has no field for it.
        file.about = read_file(&path)
            .map(|saved| saved.about)
            .unwrap_or_default();
    }
    let staging = folder.join(format!(".{name}.tmp"));
    fs::write(&staging, file.to_text())?;
    fs::rename(&staging, &path).with_context(|| format!("Could not write {name}"))?;
    Ok(format!("{WORKFLOW_FOLDER}/{name}"))
}

fn people(snapshot: &ControlSnapshot) -> (Vec<AgentProfile>, Vec<Team>) {
    let mut agents = Vec::new();
    let mut teams = Vec::new();
    for record in &snapshot.records {
        match record {
            ControlRecord::Agent(agent) => agents.push(agent.clone()),
            ControlRecord::Team(team) => teams.push(team.clone()),
            _ => {}
        }
    }
    (agents, teams)
}
fn build(
    snapshot: &ControlSnapshot,
    project_id: Uuid,
    project: &Path,
    mut file: WorkflowFile,
) -> Result<Workflow> {
    let (test, build) = project_commands(project);
    for command in file.stages.iter_mut().flat_map(|stage| &mut stage.check) {
        *command = command.replace("{test}", &test).replace("{build}", &build);
    }
    let (agents, teams) = people(snapshot);
    let workflow = file
        .into_workflow(project_id, &agents, &teams)
        .map_err(anyhow::Error::msg)?;
    let mut records = snapshot.records.clone();
    records.push(ControlRecord::Workflow(workflow.clone()));
    crate::control::validate(&ControlSnapshot {
        revision: snapshot.revision,
        records,
    })?;
    Ok(workflow)
}

/// Open a file or template for editing. Agents it describes that the user does
/// not have are saved first; the workflow itself is not.
pub(crate) fn open(
    control: &ControlStore,
    project_id: Uuid,
    project: &Path,
    origin: &WorkflowOrigin,
    defaults: &AgentDefaults,
    pin: impl Fn(ControlRecord) -> ControlRecord,
) -> Result<Workflow> {
    let file = match origin {
        WorkflowOrigin::Template { name } => templates()
            .into_iter()
            .find(|template| template.name == *name)
            .context("This template is not part of this version of Ion")?,
        WorkflowOrigin::File { file } => {
            ensure!(
                Path::new(file)
                    .file_name()
                    .is_some_and(|name| name == file.as_str())
                    && file.to_ascii_lowercase().ends_with(".json"),
                "Choose a workflow file from this project"
            );
            let folder = folder(project)?.context("This project has no workflow files")?;
            read_file(&folder.join(file))?
        }
    };
    let mut snapshot = control.load()?;
    let (known, _) = people(&snapshot);
    // Reject a broken file before it leaves any agents behind.
    let mut trial = snapshot.clone();
    let wanted: Vec<AgentProfile> = file
        .missing_agents(&known)
        .into_iter()
        .map(|agent| AgentProfile {
            id: Uuid::new_v4(),
            name: agent.name.trim().to_owned(),
            expertise: agent.expertise.clone(),
            instructions: agent.instructions.clone(),
            provider: defaults.provider,
            account_id: defaults.account_id,
            model: defaults.model.clone(),
            expected_output: agent.result.clone(),
            execution: Default::default(),
            access: agent.access(),
            max_parallel_tasks: 1,
        })
        .collect();
    trial
        .records
        .extend(wanted.iter().cloned().map(ControlRecord::Agent));
    build(&trial, project_id, project, file.clone())?;
    for agent in wanted {
        snapshot = control.save(snapshot.revision, pin(ControlRecord::Agent(agent)))?;
    }
    build(&snapshot, project_id, project, file)
}

/// The whole question, because an installed agent has its own instructions.
fn question(agents: &[AgentProfile], project: &Path, description: &str) -> String {
    let agents = if agents.is_empty() {
        "none saved yet, so describe the ones you need in \"agents\"".to_owned()
    } else {
        agents
            .iter()
            .map(|agent| format!("\"{}\" ({})", agent.name, agent.expertise))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (test, build) = project_commands(project);
    format!(
        r#"Design a workflow for software and knowledge work. Do not use tools, read files or do the work. Reply with one JSON object and nothing else:
{{"name": string, "goal": string, "agents": [{{"name": string, "expertise": string, "instructions": string, "result": string, "may": ["write", "commands", "network"]}}], "stages": [{{"title": string, "instructions": string, "agent": string, "together": [{{"agent": string, "instructions": string}}], "check": [string], "requiresDecision": boolean, "onFail": number, "maxRounds": number}}]}}

Rules:
- Use 1 to 12 stages, in order. Give only the fields a stage needs, and no others.
- "agent" names who does a stage. Agents the user already has: {agents}. Put only new ones in "agents", with the least access in "may" that their work needs.
- "check" lists exact commands. Ion runs them and reads their exit codes, so use one instead of asking an agent whether tests pass. This project's tests run with "{test}" and it builds with "{build}". No pipes or shell syntax.
- "together" gives 2 to 6 agents separate parts to do at the same time, when the parts touch different files. Follow it with a check. It can only name agents the user already has.
- A stage has exactly one of agent, together or check.
- "onFail" is the zero-based index of an earlier stage that gets the work back when a check or a review fails. "maxRounds" (1 to 10) limits how often. Build, check, review loops are the usual shape.
- Set "requiresDecision" before publishing, deploying, merging, spending, deleting or contacting anyone.
- Instructions say what to do and what done looks like. Never claim an app or account is connected.

The workflow should do this:
{description}"#
    )
}

/// Ask an installed agent for a draft. Agents it proposes are not saved here:
/// their stages open unassigned, for the user to decide.
pub(crate) fn draft(
    snapshot: &ControlSnapshot,
    project_id: Uuid,
    project: &Path,
    description: String,
    ask: impl FnOnce(String) -> Result<String>,
) -> Result<Workflow> {
    ensure!(
        !description.trim().is_empty() && description.len() <= 16_000,
        "Describe the workflow in at most 16000 characters"
    );
    let (agents, _) = people(snapshot);
    let answer = ask(question(&agents, project, &description))?;
    let file = WorkflowFile::parse(&answer).map_err(|_| {
        anyhow::anyhow!("The draft could not be read. Try again, or add the stages yourself")
    })?;
    let mut workflow = build(snapshot, project_id, project, file)?;
    workflow.prompt = description;
    Ok(workflow)
}

/// Run one question in an empty folder with an installed agent.
pub(crate) fn ask(
    provider: ProviderKind,
    mut options: crate::driver::DriverStartOptions,
    prompt: String,
) -> Result<String> {
    let folder = std::env::temp_dir().join(format!("ion-draft-{}", Uuid::new_v4()));
    fs::create_dir_all(&folder)?;
    options.cwd = folder.clone();
    let (wake, _wakes) = smol::channel::bounded(1);
    let (events, receiver) = crate::driver::event_channel(wake);
    let answer = crate::driver::start_local(provider, options, events).and_then(|handle| {
        crate::one_shot::answer(
            provider,
            &handle,
            &receiver,
            prompt,
            &AtomicBool::new(false),
            DRAFT_TIMEOUT,
        )
    });
    // The process may still hold its folder for a moment; the OS clears it later.
    let _ = fs::remove_dir_all(&folder);
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use waku_protocol::control::StageAction;

    struct Fixture {
        project: PathBuf,
        control: ControlStore,
    }
    impl Fixture {
        fn new() -> Self {
            let project =
                std::env::temp_dir().join(format!("ion-workflow-files-{}", Uuid::new_v4()));
            fs::create_dir_all(&project).unwrap();
            fs::write(project.join("Cargo.toml"), "").unwrap();
            Self {
                control: ControlStore::new(project.join("control.db")),
                project,
            }
        }
        fn open(&self, origin: WorkflowOrigin) -> Result<Workflow> {
            let defaults = AgentDefaults {
                provider: ProviderKind::Codex,
                account_id: None,
                model: None,
            };
            open(
                &self.control,
                Uuid::new_v4(),
                &self.project,
                &origin,
                &defaults,
                |record| record,
            )
        }
        fn file(&self, name: &str, text: &str) {
            fs::create_dir_all(self.project.join(WORKFLOW_FOLDER)).unwrap();
            fs::write(self.project.join(WORKFLOW_FOLDER).join(name), text).unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.project);
        }
    }
    fn template(name: &str) -> WorkflowOrigin {
        WorkflowOrigin::Template { name: name.into() }
    }

    #[test]
    fn a_template_brings_its_agents_once_and_uses_the_projects_own_tests() {
        let f = Fixture::new();
        let workflow = f.open(template("Build a feature")).unwrap();
        let StageAction::Check { commands } = &workflow.stages[1].action else {
            panic!("expected a check");
        };
        assert_eq!(commands[0].argv, ["cargo", "test"]);
        let agents = people(&f.control.load().unwrap()).0;
        assert_eq!(agents.len(), 2);
        assert!(
            agents
                .iter()
                .all(|agent| agent.provider == ProviderKind::Codex)
        );
        let reviewer = agents
            .iter()
            .find(|agent| agent.name == "Reviewer")
            .unwrap();
        assert!(!reviewer.access.workspace_write && !reviewer.access.shell);
        // The next loop reuses both instead of making twins.
        f.open(template("Review and improve")).unwrap();
        assert_eq!(people(&f.control.load().unwrap()).0.len(), 2);
        assert!(f.open(template("Nothing")).is_err());
    }

    #[test]
    fn a_saved_workflow_goes_into_the_project_and_comes_back() {
        let f = Fixture::new();
        let mut workflow = f.open(template("Fix a bug")).unwrap();
        workflow.name = "Fix: a Bug!".into();
        let snapshot = f.control.load().unwrap();
        let saved = f
            .control
            .save(snapshot.revision, ControlRecord::Workflow(workflow.clone()))
            .unwrap();
        let path = export(&f.project, &saved, workflow.id).unwrap();
        assert_eq!(path, ".ion/workflows/fix-a-bug.json");
        let listed = files(&f.project).unwrap();
        assert_eq!((listed.len(), listed[0].name.as_str()), (1, "Fix: a Bug!"));
        let again = f
            .open(WorkflowOrigin::File {
                file: "fix-a-bug.json".into(),
            })
            .unwrap();
        assert_eq!(again.stages.len(), workflow.stages.len());
        assert_ne!(again.id, workflow.id);
        // A second export replaces the first and leaves nothing else behind.
        export(&f.project, &saved, workflow.id).unwrap();
        assert_eq!(
            fs::read_dir(f.project.join(WORKFLOW_FOLDER))
                .unwrap()
                .count(),
            1
        );
        assert!(export(&f.project, &saved, Uuid::new_v4()).is_err());
    }

    #[test]
    fn a_broken_or_outside_file_is_reported_and_leaves_no_agents() {
        let f = Fixture::new();
        assert!(files(&f.project).unwrap().is_empty());
        f.file("broken.json", "{");
        f.file(
            "pipe.json",
            r#"{"name":"P","agents":[{"name":"New"}],"stages":[{"title":"A","agent":"New"},{"title":"B","check":["a | b"]}]}"#,
        );
        f.file("notes.txt", "not a workflow");
        let listed = files(&f.project).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed[0].error.is_some() && listed[1].error.is_none());
        let open = |file: &str| f.open(WorkflowOrigin::File { file: file.into() });
        assert!(
            open("pipe.json")
                .unwrap_err()
                .to_string()
                .contains("Stage 2")
        );
        assert!(people(&f.control.load().unwrap()).0.is_empty());
        for outside in [
            "../secret.json",
            "..\\secret.json",
            "/etc/x.json",
            "notes.txt",
        ] {
            assert!(open(outside).is_err(), "{outside}");
        }
    }

    #[test]
    fn an_installed_agent_drafts_a_workflow_that_still_needs_saving() {
        let f = Fixture::new();
        f.open(template("Build a feature")).unwrap();
        let snapshot = f.control.load().unwrap();
        let workflow = draft(
            &snapshot,
            Uuid::new_v4(),
            &f.project,
            "Ship the login page".into(),
            |question| {
                assert!(question.contains("\"Builder\" (Implementation)"));
                assert!(question.contains("cargo test"));
                assert!(question.ends_with("Ship the login page"));
                Ok(r#"Sure! {"name":"Login","agents":[{"name":"Writer"}],"stages":[{"title":"Build","agent":"Builder"},
                    {"title":"Test","check":["cargo test"],"onFail":0},{"title":"Docs","agent":"Writer"}]}"#
                    .into())
            },
        )
        .unwrap();
        assert_eq!(workflow.prompt, "Ship the login page");
        assert_eq!(workflow.stages[1].max_rounds, Some(3));
        assert!(
            workflow.stages[2].action.is_team(),
            "a new agent is not added silently"
        );
        assert_eq!(
            f.control.load().unwrap().records.len(),
            snapshot.records.len()
        );
        let refused = draft(&snapshot, Uuid::new_v4(), &f.project, "x".into(), |_| {
            Ok("I cannot do that".into())
        });
        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("could not be read")
        );
        assert!(
            draft(
                &snapshot,
                Uuid::new_v4(),
                &f.project,
                " ".into(),
                |_| unreachable!()
            )
            .is_err()
        );
    }

    #[test]
    fn project_commands_follow_its_files() {
        let f = Fixture::new();
        assert_eq!(project_commands(&f.project).0, "cargo test");
        fs::write(f.project.join("package.json"), "{}").unwrap();
        assert_eq!(project_commands(&f.project).0, "npm run test");
        fs::write(f.project.join("bun.lock"), "").unwrap();
        assert_eq!(project_commands(&f.project).1, "bun run build");
    }
}
