//! A workflow as a file people can read, share and keep in their project. It
//! names its agents and spells its commands the way they are typed. It never
//! holds a harness, model or account, because those belong to one person.
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::control::{
    AgentProfile, StageAction, StageBranch, StageCommand, Team, Workflow, WorkflowStage,
    WorkflowTarget, WorkflowTransition,
};
use crate::teams::AgentAccess;

/// Where a project keeps its shared workflows.
pub const WORKFLOW_FOLDER: &str = ".ion/workflows";
pub const MAX_WORKFLOW_FILE: u64 = 256 * 1024;
const CHECK_SECONDS: u32 = 900;
const DEFAULT_ROUNDS: u8 = 3;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowFile {
    pub name: String,
    /// One line for people choosing between workflows.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// What a run should achieve; people edit it before starting.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goal: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<FileAgent>,
    pub stages: Vec<FileStage>,
}
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileAgent {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expertise: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instructions: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub result: String,
    /// `write`, `commands` and `network`. Reading the project is always on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub may: Vec<Grant>,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Grant {
    Write,
    Commands,
    Network,
}
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileStage {
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instructions: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    /// Agents that work at the same time, each on its own part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub together: Vec<FilePart>,
    /// Commands Ion runs itself; each must exit with 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_decision: bool,
    /// Zero-based stage that gets the work back when this one fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_fail: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rounds: Option<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<String>,
    /// Any other route, exactly as the editor saves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<WorkflowTransition>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilePart {
    pub agent: String,
    pub instructions: String,
}

/// Where an unsaved workflow comes from.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum WorkflowOrigin {
    /// A ready-made loop that ships with Ion, by name.
    Template { name: String },
    /// A file in the project's workflow folder.
    File { file: String },
}

/// A workflow file found in a project.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowFileEntry {
    pub file: String,
    pub name: String,
    pub about: String,
    pub error: Option<String>,
}

impl WorkflowFile {
    /// Read a file, or a model's reply with a file somewhere inside it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let json = match (text.find('{'), text.rfind('}')) {
            (Some(start), Some(end)) if start < end => &text[start..=end],
            _ => text.trim(),
        };
        serde_json::from_str(json).map_err(|error| format!("This is not a workflow file: {error}"))
    }
    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).map_or_else(|_| String::new(), |text| text + "\n")
    }

    /// Agents the file describes that the user does not have yet.
    pub fn missing_agents(&self, agents: &[AgentProfile]) -> Vec<&FileAgent> {
        self.agents
            .iter()
            .filter(|wanted| find_agent(agents, &wanted.name).is_none())
            .collect()
    }

    /// Turn it into an editable workflow. A worker that does not exist leaves
    /// a stage to assign by hand instead of failing the whole file.
    pub fn into_workflow(
        self,
        project_id: Uuid,
        agents: &[AgentProfile],
        teams: &[Team],
    ) -> Result<Workflow, String> {
        let count = self.stages.len();
        let stages = self
            .stages
            .into_iter()
            .enumerate()
            .map(|(index, stage)| {
                stage
                    .into_stage(index, count, agents, teams)
                    .map_err(|error| format!("Stage {}: {error}", index + 1))
            })
            .collect::<Result<_, _>>()?;
        Ok(Workflow {
            id: Uuid::new_v4(),
            name: self.name,
            project_id,
            prompt: self.goal,
            stages,
            limits: None,
        })
    }

    /// The shareable form of a saved workflow, with the agents it needs.
    pub fn from_workflow(workflow: &Workflow, agents: &[AgentProfile], teams: &[Team]) -> Self {
        let mut used: Vec<&AgentProfile> = Vec::new();
        let mut name_of = |id: Uuid| {
            let agent = agents.iter().find(|agent| agent.id == id)?;
            if !used.iter().any(|known| known.id == agent.id) {
                used.push(agent);
            }
            Some(agent.name.clone())
        };
        let count = workflow.stages.len();
        let stages = workflow
            .stages
            .iter()
            .enumerate()
            .map(|(index, stage)| {
                let mut file = FileStage {
                    title: stage.title.clone(),
                    instructions: stage.instructions.clone(),
                    requires_decision: stage.requires_decision,
                    max_rounds: stage.max_rounds,
                    documents: stage.required_formats.clone(),
                    ..Default::default()
                };
                match &stage.action {
                    StageAction::Team => {
                        file.team = teams
                            .iter()
                            .find(|team| Some(team.id) == stage.team_id)
                            .map(|team| team.name.clone());
                    }
                    StageAction::Agent { agent_id } => {
                        file.agent = name_of(*agent_id);
                    }
                    StageAction::Together { branches } => {
                        file.together = branches
                            .iter()
                            .map(|branch| FilePart {
                                agent: name_of(branch.agent_id).unwrap_or_default(),
                                instructions: branch.instructions.clone(),
                            })
                            .collect();
                    }
                    StageAction::Check { commands } => {
                        file.check = commands.iter().map(StageCommand::display).collect();
                        file.minutes = commands
                            .iter()
                            .map(|command| command.timeout_seconds.div_ceil(60))
                            .max()
                            .filter(|minutes| *minutes != CHECK_SECONDS / 60);
                    }
                }
                match &stage.transition {
                    WorkflowTransition::Next => {}
                    WorkflowTransition::OnResult {
                        on_pass,
                        on_fail: WorkflowTarget::Stage { index: back },
                    } if *on_pass == after(index, count) => file.on_fail = Some(*back),
                    other => file.route = Some(other.clone()),
                }
                file
            })
            .collect();
        Self {
            name: workflow.name.clone(),
            about: String::new(),
            goal: workflow.prompt.clone(),
            agents: used.into_iter().map(FileAgent::from_profile).collect(),
            stages,
        }
    }
}

fn after(index: usize, count: usize) -> WorkflowTarget {
    if index + 1 < count {
        WorkflowTarget::Stage {
            index: (index + 1) as u16,
        }
    } else {
        WorkflowTarget::Finish
    }
}
fn find_agent<'a>(agents: &'a [AgentProfile], name: &str) -> Option<&'a AgentProfile> {
    agents
        .iter()
        .find(|agent| agent.name.trim().eq_ignore_ascii_case(name.trim()))
}

impl FileAgent {
    fn from_profile(agent: &AgentProfile) -> Self {
        let access = &agent.access;
        Self {
            name: agent.name.clone(),
            expertise: agent.expertise.clone(),
            instructions: agent.instructions.clone(),
            result: agent.expected_output.clone(),
            may: [
                (access.workspace_write, Grant::Write),
                (access.shell, Grant::Commands),
                (access.network, Grant::Network),
            ]
            .into_iter()
            .filter_map(|(allowed, grant)| allowed.then_some(grant))
            .collect(),
        }
    }
    /// The access this agent asks for. Connected apps are never part of a file.
    pub fn access(&self) -> AgentAccess {
        AgentAccess {
            workspace_write: self.may.contains(&Grant::Write),
            shell: self.may.contains(&Grant::Commands),
            network: self.may.contains(&Grant::Network),
            ..Default::default()
        }
    }
}
impl FileStage {
    fn into_stage(
        self,
        index: usize,
        count: usize,
        agents: &[AgentProfile],
        teams: &[Team],
    ) -> Result<WorkflowStage, String> {
        let workers = [
            self.agent.is_some(),
            self.team.is_some(),
            !self.check.is_empty(),
            !self.together.is_empty(),
        ];
        if workers.iter().filter(|given| **given).count() > 1 {
            return Err("Choose one of agent, team, together or check".into());
        }
        let mut team_id = None;
        let action = if !self.check.is_empty() {
            let seconds = self
                .minutes
                .map_or(CHECK_SECONDS, |minutes| minutes.clamp(1, 60) * 60);
            let mut commands = Vec::new();
            for text in &self.check {
                commands.extend(StageCommand::parse(text, seconds)?);
            }
            StageAction::Check { commands }
        } else if !self.together.is_empty() {
            let branches = self
                .together
                .into_iter()
                .map(|part| {
                    let agent = find_agent(agents, &part.agent)
                        .ok_or_else(|| format!("There is no agent named \"{}\"", part.agent))?;
                    Ok(StageBranch {
                        agent_id: agent.id,
                        instructions: part.instructions,
                    })
                })
                .collect::<Result<_, String>>()?;
            StageAction::Together { branches }
        } else if let Some(agent) = self
            .agent
            .as_deref()
            .and_then(|name| find_agent(agents, name))
        {
            StageAction::Agent { agent_id: agent.id }
        } else {
            team_id = self.team.as_deref().and_then(|name| {
                let name = name.trim();
                let team = teams
                    .iter()
                    .find(|team| team.name.trim().eq_ignore_ascii_case(name))?;
                Some(team.id)
            });
            StageAction::Team
        };
        // Work only goes back, and only checks and agents report a result.
        let back = self
            .on_fail
            .filter(|target| usize::from(*target) < index)
            .filter(|_| {
                matches!(
                    action,
                    StageAction::Agent { .. } | StageAction::Check { .. }
                )
            });
        let transition = match (self.route, back) {
            (Some(route), _) => route,
            (None, Some(back)) => WorkflowTransition::OnResult {
                on_pass: after(index, count),
                on_fail: WorkflowTarget::Stage { index: back },
            },
            (None, None) => WorkflowTransition::Next,
        };
        // A short title often says it all; an agent still needs some instruction.
        let instructions = match &action {
            StageAction::Team | StageAction::Agent { .. }
                if self.instructions.trim().is_empty() =>
            {
                self.title.clone()
            }
            _ => self.instructions,
        };
        Ok(WorkflowStage {
            title: self.title,
            instructions,
            requires_decision: self.requires_decision,
            max_rounds: if back.is_some() {
                Some(self.max_rounds.unwrap_or(DEFAULT_ROUNDS).clamp(1, 10))
            } else {
                self.max_rounds
            },
            required_formats: self.documents,
            transition,
            team_id,
            action,
            ..Default::default()
        })
    }
}

/// Ready-made loops that come with Ion, in the order people see them.
pub fn templates() -> Vec<WorkflowFile> {
    [
        include_str!("workflow_files/feature.json"),
        include_str!("workflow_files/fix.json"),
        include_str!("workflow_files/review.json"),
        include_str!("workflow_files/tests.json"),
        include_str!("workflow_files/design.json"),
        include_str!("workflow_files/model.json"),
        include_str!("workflow_files/media.json"),
        include_str!("workflow_files/research.json"),
    ]
    .into_iter()
    .filter_map(|text| WorkflowFile::parse(text).ok())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str) -> AgentProfile {
        serde_json::from_value(serde_json::json!({"id":Uuid::new_v4(),"name":name,"expertise":"Code",
            "instructions":"Work carefully","provider":"claude","model":"private-model","accountId":Uuid::new_v4(),
            "access":{"workspaceWrite":true,"shell":true}}))
        .unwrap()
    }
    fn file(stages: serde_json::Value) -> WorkflowFile {
        serde_json::from_value(serde_json::json!({"name":"Feature","stages":stages})).unwrap()
    }

    #[test]
    fn a_reply_becomes_agents_checks_and_a_bounded_loop() {
        let builder = agent("Builder");
        let reply = format!(
            "Here it is:\n```json\n{}\n```",
            serde_json::json!({"name":"Feature","goal":"Build it","stages":[
                {"title":"Build","instructions":"Write it","agent":"builder"},
                {"title":"Check","check":["bun test && bun run check"],"onFail":0,"maxRounds":40},
                {"title":"Notes","instructions":"Write them","agent":"Nobody","requiresDecision":true}
            ]})
        );
        let workflow = WorkflowFile::parse(&reply)
            .unwrap()
            .into_workflow(Uuid::new_v4(), &[builder.clone()], &[])
            .unwrap();
        assert_eq!(
            workflow.stages[0].action,
            StageAction::Agent {
                agent_id: builder.id
            }
        );
        let StageAction::Check { commands } = &workflow.stages[1].action else {
            panic!("expected a check");
        };
        assert_eq!(commands[1].argv, ["bun", "run", "check"]);
        assert_eq!(workflow.stages[1].max_rounds, Some(10));
        assert_eq!(
            workflow.stages[1].transition,
            WorkflowTransition::OnResult {
                on_pass: WorkflowTarget::Stage { index: 2 },
                on_fail: WorkflowTarget::Stage { index: 0 },
            }
        );
        assert_eq!(workflow.stages[2].action, StageAction::Team);
    }

    #[test]
    fn mistakes_name_their_stage_and_a_forward_loop_is_ignored() {
        let build = |stages| file(stages).into_workflow(Uuid::new_v4(), &[], &[]);
        let shell = build(serde_json::json!([{"title":"T","check":["a | b"]}]));
        assert!(shell.unwrap_err().starts_with("Stage 1: "));
        let both = build(serde_json::json!([{"title":"T","check":["make"],"agent":"A"}]));
        assert!(both.unwrap_err().contains("Choose one"));
        let stranger =
            build(serde_json::json!([{"title":"T","together":[{"agent":"A","instructions":"x"}]}]));
        assert!(stranger.unwrap_err().contains("no agent named"));
        let forward =
            build(serde_json::json!([{"title":"T","check":["make"],"onFail":3},{"title":"U"}]));
        assert_eq!(
            forward.unwrap().stages[0].transition,
            WorkflowTransition::Next
        );
        assert!(WorkflowFile::parse("Sorry, no").is_err());
        assert!(WorkflowFile::parse(r#"{"name":"x","stages":[],"model":"mine"}"#).is_err());
    }

    #[test]
    fn a_saved_workflow_survives_a_round_trip_and_leaves_private_choices_behind() {
        let agents = [agent("Builder"), agent("Unused")];
        let original = file(serde_json::json!([
            {"title":"Build","instructions":"Write it","agent":"Builder","documents":["md"]},
            {"title":"Check","check":["cargo test --locked","git grep \"two words\""],"minutes":30,"onFail":0,"maxRounds":4},
            {"title":"Both","together":[{"agent":"Builder","instructions":"API"},{"agent":"Builder","instructions":"Page"}]},
            {"title":"Go","agent":"Builder","requiresDecision":true,"route":{"type":"goTo","target":{"type":"finish"}}}
        ]))
        .into_workflow(Uuid::new_v4(), &agents, &[])
        .unwrap();
        let file = WorkflowFile::from_workflow(&original, &agents, &[]);
        let text = file.to_text();
        assert!(!text.contains("private-model") && !text.contains("accountId"));
        assert_eq!(file.agents.len(), 1, "only the agents it uses");
        assert_eq!(file.agents[0].may, [Grant::Write, Grant::Commands]);
        let again = WorkflowFile::parse(&text)
            .unwrap()
            .into_workflow(original.project_id, &agents, &[])
            .unwrap();
        assert_eq!(again.stages.len(), 4);
        for (a, b) in again.stages.iter().zip(&original.stages) {
            assert_eq!(
                serde_json::to_value(a).unwrap(),
                serde_json::to_value(b).unwrap()
            );
        }
    }

    #[test]
    fn every_template_loads_with_its_own_agents_and_can_go_round() {
        let all = templates();
        assert_eq!(all.len(), 8, "a template that does not parse is left out");
        for template in all {
            assert!(!template.about.is_empty() && !template.goal.is_empty());
            for stage in &template.stages {
                if let Some(agent) = &stage.agent {
                    assert!(
                        template.agents.iter().any(|known| known.name == *agent),
                        "{} needs {agent}",
                        template.name
                    );
                }
            }
            // The daemon fills in the project's own commands before opening one.
            let agents: Vec<_> = template
                .agents
                .iter()
                .map(|known| agent(&known.name))
                .collect();
            let name = template.name.clone();
            let workflow = template
                .into_workflow(Uuid::new_v4(), &agents, &[])
                .unwrap();
            assert!(
                workflow
                    .stages
                    .iter()
                    .any(|stage| stage.max_rounds.is_some()),
                "{name} should be a loop"
            );
            assert!(workflow.stages.iter().all(|stage| !stage.action.is_team()));
        }
    }
}
