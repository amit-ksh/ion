//! What this computer still lacks before agents can start here. Asked when the
//! user starts work, so nothing half-begins on a computer that cannot do it.
use std::path::Path;

use anyhow::{Result, ensure};
use uuid::Uuid;
use waku_protocol::control::{AgentProfile, ControlRecord, StageAction};
use waku_protocol::model::ProviderKind;
use waku_protocol::settings::DaemonSettings;
use waku_protocol::teams::ExecutionEnvironment;

/// The agents a team, workflow or routine will use, each once.
pub(crate) fn agents_of(records: &[ControlRecord], definition: Uuid) -> Vec<&AgentProfile> {
    let mut wanted = Vec::new();
    let team = |id: Uuid, wanted: &mut Vec<Uuid>| {
        for record in records {
            if let ControlRecord::Team(team) = record
                && team.id == id
            {
                wanted.extend(team.members.iter().map(|member| member.agent_id));
            }
        }
    };
    let workflow = |id: Uuid, wanted: &mut Vec<Uuid>| {
        for record in records {
            let ControlRecord::Workflow(workflow) = record else {
                continue;
            };
            if workflow.id != id {
                continue;
            }
            for stage in &workflow.stages {
                match &stage.action {
                    StageAction::Team => {
                        if let Some(id) = stage.team_id {
                            team(id, wanted);
                        }
                    }
                    StageAction::Agent { agent_id } => wanted.push(*agent_id),
                    StageAction::Together { branches } => {
                        wanted.extend(branches.iter().map(|branch| branch.agent_id))
                    }
                    StageAction::Check { .. } => {}
                }
            }
        }
    };
    team(definition, &mut wanted);
    workflow(definition, &mut wanted);
    for record in records {
        if let ControlRecord::Routine(routine) = record
            && routine.id == definition
        {
            if let Some(id) = routine.workflow_id {
                workflow(id, &mut wanted);
            } else if let Some(id) = routine.team_id {
                team(id, &mut wanted);
            }
        }
    }
    records
        .iter()
        .filter_map(|record| match record {
            ControlRecord::Agent(agent) if wanted.contains(&agent.id) => Some(agent),
            _ => None,
        })
        .collect()
}

/// Refuse work this computer cannot do, naming everything that is missing.
pub(crate) fn check(
    settings: &DaemonSettings,
    project: &Path,
    agents: &[&AgentProfile],
) -> Result<()> {
    let missing = missing(settings, project, agents, |provider| {
        crate::model::provider_probe(
            provider,
            settings
                .provider_binary_overrides
                .get(&provider)
                .map(String::as_str),
        )
        .path
        .is_some()
    });
    ensure!(
        missing.is_empty(),
        "This computer is not ready for this work. {}",
        missing.join(". ")
    );
    Ok(())
}
fn missing(
    settings: &DaemonSettings,
    project: &Path,
    agents: &[&AgentProfile],
    installed: impl Fn(ProviderKind) -> bool,
) -> Vec<String> {
    let mut missing = Vec::new();
    if !project.is_dir() {
        missing.push(format!(
            "The project folder is missing: {}",
            project.display()
        ));
    }
    for agent in agents {
        // Its harness runs elsewhere. Another computer checks this itself.
        if agent.execution.environment != ExecutionEnvironment::Local
            || agent.execution.computer.is_some()
        {
            continue;
        }
        let provider = agent.provider;
        let name = provider.display_name();
        let problem = if settings.disabled_providers.contains(&provider) {
            Some(format!("{name} is turned off in Settings"))
        } else if provider == ProviderKind::Nebius {
            // Ion's own agent needs a model server instead of a program. Without
            // a chosen model, finding one would wait on the network.
            agent.model.as_deref().and_then(|model| {
                crate::model_servers::connect(Some(model))
                    .err()
                    .map(|error| format!("{error:#}"))
            })
        } else if !installed(provider) {
            Some(format!("{name} is not installed"))
        } else {
            match crate::accounts::home(settings, provider, agent.account_id) {
                Err(error) => Some(format!("{error:#}")),
                Ok(home) => crate::accounts::signed_out(provider, home.as_deref()).then(|| {
                    let account = settings
                        .harness_accounts
                        .iter()
                        .find(|account| Some(account.id) == agent.account_id);
                    match account {
                        Some(account) => {
                            format!(
                                "{name} is not signed in to the account \"{}\"",
                                account.name
                            )
                        }
                        None => format!("{name} is not signed in"),
                    }
                }),
            }
        };
        // Agents that share a harness share its problem.
        if let Some(problem) = problem
            && !missing.contains(&problem)
        {
            missing.push(problem);
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use waku_protocol::accounts::HarnessAccount;
    use waku_protocol::control::{StageBranch, Team, TeamMember, Workflow, WorkflowStage};

    fn agent(provider: ProviderKind, account_id: Option<Uuid>) -> AgentProfile {
        AgentProfile {
            id: Uuid::new_v4(),
            name: "Builder".into(),
            expertise: String::new(),
            instructions: String::new(),
            provider,
            account_id,
            model: None,
            expected_output: String::new(),
            execution: Default::default(),
            access: Default::default(),
            max_parallel_tasks: 1,
        }
    }

    #[test]
    fn everything_missing_is_named_once_and_a_ready_computer_passes() {
        let folder = std::env::temp_dir().join(format!("ion-ready-{}", Uuid::new_v4()));
        let work = HarnessAccount {
            id: Uuid::new_v4(),
            provider: ProviderKind::Codex,
            name: "Work".into(),
            directory: folder.join("codex-work"),
        };
        std::fs::create_dir_all(&work.directory).unwrap();
        let codex = agent(ProviderKind::Codex, Some(work.id));
        let (grok, other) = (
            agent(ProviderKind::Grok, None),
            agent(ProviderKind::Grok, None),
        );
        let mut settings = DaemonSettings::default();
        settings.harness_accounts.push(work.clone());

        let problems = missing(
            &settings,
            &folder.join("gone"),
            &[&codex, &grok, &other],
            |provider| provider == ProviderKind::Codex,
        );
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("project folder"));
        assert!(problems[1].contains("not signed in to the account \"Work\""));
        assert!(problems[2].contains("not installed"));

        std::fs::write(work.directory.join("auth.json"), "{}").unwrap();
        assert!(missing(&settings, &folder, &[&codex, &grok], |_| true).is_empty());
        settings.disabled_providers.push(ProviderKind::Grok);
        let problems = missing(&settings, &folder, &[&codex, &grok], |_| true);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("turned off"));
        let mut away = grok.clone();
        away.execution.computer = Some(Uuid::new_v4());
        assert!(missing(&settings, &folder, &[&away], |_| false).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_workflow_needs_the_agents_of_all_its_stages() {
        let agents: Vec<_> = (0..5).map(|_| agent(ProviderKind::Claude, None)).collect();
        let team = Team {
            id: Uuid::new_v4(),
            name: "Team".into(),
            objective: String::new(),
            limits: None,
            members: vec![TeamMember {
                agent_id: agents[0].id,
                parent_id: None,
            }],
        };
        let stage = |action, team_id| WorkflowStage {
            action,
            team_id,
            ..Default::default()
        };
        let workflow = Workflow {
            id: Uuid::new_v4(),
            name: "Loop".into(),
            project_id: Uuid::new_v4(),
            prompt: String::new(),
            stages: vec![
                stage(StageAction::Team, Some(team.id)),
                stage(
                    StageAction::Agent {
                        agent_id: agents[1].id,
                    },
                    None,
                ),
                stage(
                    StageAction::Together {
                        branches: agents[2..4]
                            .iter()
                            .map(|agent| StageBranch {
                                agent_id: agent.id,
                                instructions: String::new(),
                            })
                            .collect(),
                    },
                    None,
                ),
            ],
            limits: None,
        };
        let (team_id, workflow_id) = (team.id, workflow.id);
        let mut records: Vec<_> = agents.iter().cloned().map(ControlRecord::Agent).collect();
        records.push(ControlRecord::Team(team));
        records.push(ControlRecord::Workflow(workflow));
        assert_eq!(agents_of(&records, team_id).len(), 1);
        assert_eq!(agents_of(&records, workflow_id).len(), 4);
        assert!(agents_of(&records, Uuid::new_v4()).is_empty());
    }
}
