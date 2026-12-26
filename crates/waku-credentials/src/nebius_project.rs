//! Personal sandbox project metadata is tied to the digest of the saved key.
//! No worker is started here; whoami is the only supported provider operation.
use crate::{CredentialKind, CredentialService, CredentialStatus};
use anyhow::{Context as _, Result, ensure};
use std::io::Read as _;

mod binding;
pub(crate) use binding::ACCOUNT_PREFIX;
use binding::{Binding, account};

#[derive(Clone, Debug)]
pub struct ProjectSummary {
    pub project_id: String,
}

pub struct ProjectAccess {
    pub project_id: String,
    pub can_execute: bool,
    pub can_list: bool,
    pub can_cancel: bool,
}

/// Bindings once named the Ion account they were made with. There is only this
/// computer now; the name keeps the saved format.
pub(crate) const OWNER: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn encode_for(service: &CredentialService, project: &str) -> Result<String> {
    let key = service
        .secret(CredentialKind::NebiusTokenFactoryApiKey)
        .context("Save your personal Token Factory API key first")?;
    serde_json::to_string(&Binding::new(project, OWNER, &key)?).map_err(Into::into)
}

fn current(service: &CredentialService) -> Result<Option<(Binding, String)>> {
    let memory = service
        .personal_projects
        .lock()
        .unwrap()
        .get(OWNER)
        .cloned();
    let raw = match memory {
        Some(raw) => Some(raw),
        None => crate::vault::get(&account(OWNER)?)?,
    };
    let Some(raw) = raw else { return Ok(None) };
    let binding: Binding =
        serde_json::from_str(&raw).context("Saved personal project is invalid; save it again")?;
    let Some(key) = service.optional_secret(CredentialKind::NebiusTokenFactoryApiKey)? else {
        return Ok(None);
    };
    Ok(binding.matches(Some(OWNER), &key).then_some((binding, key)))
}

impl CredentialService {
    pub fn save_nebius_project(&self, project: &str) -> Result<CredentialStatus> {
        let encoded = encode_for(self, project.trim())?;
        match crate::vault::set(&account(OWNER)?, &encoded) {
            Ok(()) => {
                self.personal_projects.lock().unwrap().remove(OWNER);
                Ok(CredentialStatus::StoredInVault)
            }
            Err(_) => {
                self.personal_projects
                    .lock()
                    .unwrap()
                    .insert(OWNER.into(), encoded);
                Ok(CredentialStatus::MemoryOnly)
            }
        }
    }

    pub fn delete_nebius_project(&self) -> Result<()> {
        crate::vault::delete(&account(OWNER)?)
            .context("Could not confirm personal project removal")?;
        self.personal_projects.lock().unwrap().remove(OWNER);
        Ok(())
    }

    pub(super) fn nebius_project_status(&self) -> CredentialStatus {
        match self.nebius_project_summary().ok().flatten() {
            None => CredentialStatus::Missing,
            Some(_) if self.personal_projects.lock().unwrap().contains_key(OWNER) => {
                CredentialStatus::MemoryOnly
            }
            Some(_) => CredentialStatus::StoredInVault,
        }
    }

    /// Non-secret summary only. Call on a worker, not during rendering.
    pub fn nebius_project_summary(&self) -> Result<Option<ProjectSummary>> {
        Ok(current(self)?.map(|(binding, _)| ProjectSummary {
            project_id: binding.project_id,
        }))
    }

    /// The saved key and AI project the personal sandbox transport authenticates
    /// with. Only valid while the key that saved it remains.
    pub fn personal_sandbox(&self) -> Result<Option<(String, String)>> {
        Ok(current(self)?.map(|(binding, key)| (key, binding.project_id)))
    }

    pub fn test_nebius_project(&self) -> Result<ProjectAccess> {
        let (binding, key) =
            current(self)?.context("Save a personal AI project for this key first")?;
        let response = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .build()?
            .get("https://api.tokenfactory.nebius.com/sandboxes/v1/whoami")
            .header("Project", &binding.project_id)
            .bearer_auth(&key)
            .send()
            .context("Could not reach Token Factory project access")?;
        ensure!(
            response.status().is_success(),
            "Project access check failed (HTTP {}). Check the key and AI project ID.",
            response.status()
        );
        let mut body = Vec::new();
        response.take(24_001).read_to_end(&mut body)?;
        ensure!(
            body.len() <= 24_000,
            "Project access response exceeded its size limit"
        );
        let value: serde_json::Value = serde_json::from_slice(&body)
            .context("Token Factory returned invalid project access data")?;
        let permissions = value
            .get("permissions")
            .and_then(serde_json::Value::as_object)
            .context("Token Factory did not return project permissions")?;
        // Replacing the key invalidates this result.
        let (latest, _) = current(self)?.context("The personal key changed; test again")?;
        ensure!(
            latest.project_id == binding.project_id && latest.key_digest == binding.key_digest,
            "Personal project changed; test again"
        );
        Ok(ProjectAccess {
            project_id: binding.project_id,
            can_execute: permissions
                .get("spawn_disposable")
                .and_then(serde_json::Value::as_bool)
                == Some(true),
            can_list: permissions.get("list").and_then(serde_json::Value::as_bool) == Some(true),
            can_cancel: permissions
                .get("cancel")
                .and_then(serde_json::Value::as_bool)
                == Some(true),
        })
    }
}
