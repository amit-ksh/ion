//! Desktop credential boundary. Values never enter settings, SQLite, logs, or model context.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

pub const TOKEN_FACTORY_BASE_URL: &str = "https://api.tokenfactory.nebius.com/v1";
const COMPOSIO_TOOLS_URL: &str = "https://backend.composio.dev/api/v3.1/tools";

pub mod composio;
pub mod inference;
pub mod nebius_project;
pub mod sandbox_image;
pub mod speech;
pub use composio::ComposioAuthConfig;
#[cfg_attr(target_os = "windows", path = "credentials/windows.rs")]
#[cfg_attr(target_os = "macos", path = "credentials/macos.rs")]
#[cfg_attr(target_os = "linux", path = "credentials/linux.rs")]
mod vault;

#[cfg(target_os = "linux")]
fn read_private_nebius_key_file(path: &std::path::Path) -> Result<String> {
    use std::os::unix::fs::PermissionsExt as _;
    let metadata = std::fs::symlink_metadata(path).context("Nebius key file is unavailable")?;
    if !metadata.file_type().is_file()
        || metadata.permissions().mode() & 0o077 != 0
        || metadata.len() == 0
        || metadata.len() > 16 * 1024
    {
        bail!("Nebius key file must be a private regular file of at most 16 KiB");
    }
    let key = std::fs::read_to_string(path).context("Could not read Nebius key file")?;
    let key = key.trim();
    if key.is_empty() || key.contains('\r') || key.contains('\n') {
        bail!("Nebius key file must contain one nonempty key");
    }
    Ok(key.to_owned())
}

/// Keys for the user's own model servers, one vault entry each.
pub mod model_key {
    use anyhow::Result;
    pub fn get(account: &str) -> Result<Option<String>> {
        crate::vault::get(account)
    }
    pub fn set(account: &str, key: &str) -> Result<()> {
        crate::vault::set(account, key)
    }
    pub fn delete(account: &str) -> Result<()> {
        crate::vault::delete(account)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CredentialKind {
    NebiusTokenFactoryApiKey,
    NebiusSandboxProject,
    ComposioScopedProjectKey,
}

impl CredentialKind {
    pub fn account(self) -> &'static str {
        match self {
            Self::NebiusTokenFactoryApiKey => "nebius-token-factory",
            Self::NebiusSandboxProject => nebius_project::ACCOUNT_PREFIX,
            Self::ComposioScopedProjectKey => "composio-project",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CredentialStatus {
    Missing,
    StoredInVault,
    MemoryOnly,
}

pub enum CredentialTest {
    NebiusModels(Vec<String>),
    NebiusProject(nebius_project::ProjectAccess),
    ComposioVerified,
}

/// Token Factory's catalog also lists embedding and image models, which cannot
/// run a task; every caller wants the chat models only.
pub fn is_chat_model(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    !["embed", "/bge-", "/e5-", "flux"]
        .iter()
        .any(|marker| id.contains(marker))
}

#[cfg(test)]
mod chat_model_tests {
    use super::is_chat_model;

    #[test]
    fn nebius_catalog_keeps_only_chat_models() {
        assert!(is_chat_model("moonshotai/Kimi-K3"));
        assert!(is_chat_model("nvidia/nemotron-3-super-120b-a12b"));
        assert!(!is_chat_model("Qwen/Qwen3-Embedding-8B"));
        assert!(!is_chat_model("BAAI/bge-en-icl"));
        assert!(!is_chat_model("intfloat/e5-mistral-7b-instruct"));
        assert!(!is_chat_model("black-forest-labs/flux-schnell"));
    }
}

/// An account someone connected in an app service.
#[derive(Clone, Debug, Deserialize)]
pub struct AppAccount {
    pub id: String,
    pub toolkit: String,
    pub status: String,
}

pub struct CredentialService {
    volatile: Mutex<HashMap<CredentialKind, String>>,
    personal_projects: Mutex<HashMap<String, String>>,
}

impl CredentialService {
    pub fn global() -> &'static Self {
        static SERVICE: OnceLock<CredentialService> = OnceLock::new();
        SERVICE.get_or_init(|| Self {
            volatile: Mutex::new(HashMap::new()),
            personal_projects: Mutex::new(HashMap::new()),
        })
    }

    /// Returns only a storage status. Run on the background executor.
    pub fn set(&self, kind: CredentialKind, value: String) -> Result<CredentialStatus> {
        let value = value.trim();
        if value.is_empty() {
            bail!("credential must not be empty")
        }
        if kind == CredentialKind::NebiusSandboxProject {
            return self.save_nebius_project(value);
        }
        self.store(kind, value.to_owned())
    }

    fn store(&self, kind: CredentialKind, value: String) -> Result<CredentialStatus> {
        match vault::set(kind.account(), &value) {
            Ok(()) => {
                self.volatile.lock().unwrap().remove(&kind);
                Ok(CredentialStatus::StoredInVault)
            }
            Err(_) => {
                self.volatile.lock().unwrap().insert(kind, value.to_owned());
                Ok(CredentialStatus::MemoryOnly)
            }
        }
    }

    pub fn status(&self, kind: CredentialKind) -> CredentialStatus {
        if kind == CredentialKind::NebiusSandboxProject {
            return self.nebius_project_status();
        }
        if self.volatile.lock().unwrap().contains_key(&kind) {
            return CredentialStatus::MemoryOnly;
        }
        match vault::get(kind.account()) {
            Ok(Some(_)) => CredentialStatus::StoredInVault,
            _ => CredentialStatus::Missing,
        }
    }

    pub fn delete(&self, kind: CredentialKind) -> Result<()> {
        if kind == CredentialKind::NebiusSandboxProject {
            return self.delete_nebius_project();
        }
        self.volatile.lock().unwrap().remove(&kind);
        vault::delete(kind.account()).context("could not confirm OS vault deletion")?;
        Ok(())
    }

    fn secret(&self, kind: CredentialKind) -> Result<String> {
        self.optional_secret(kind)?
            .context("credential has not been configured")
    }

    fn optional_secret(&self, kind: CredentialKind) -> Result<Option<String>> {
        if let Some(value) = self.volatile.lock().unwrap().get(&kind) {
            return Ok(Some(value.clone()));
        }
        vault::get(kind.account())
    }

    /// The daemon reads the same user vault entry at runtime. A memory-only
    /// desktop key cannot cross the process boundary and must be saved again
    /// after the OS credential store becomes available.
    pub fn nebius_runtime_key(&self) -> Result<String> {
        #[cfg(target_os = "linux")]
        if let Some(path) = std::env::var_os("WAKU_NEBIUS_KEY_FILE") {
            return read_private_nebius_key_file(std::path::Path::new(&path));
        }
        vault::get(CredentialKind::NebiusTokenFactoryApiKey.account())?
            .context("Save a Nebius key in the OS vault before starting a task")
    }

    pub fn nebius_model_ids(&self) -> Result<Vec<String>> {
        let transport = inference::Inference::catalog(self)?;
        #[derive(Deserialize)]
        struct Model {
            id: String,
        }
        #[derive(Deserialize)]
        struct Catalog {
            data: Vec<Model>,
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let response = transport
            .request(&client, "models")?
            .send()
            .context("could not reach Nebius Token Factory")?;
        if !response.status().is_success() {
            bail!(
                "Nebius rejected the key or catalog request (HTTP {})",
                response.status()
            );
        }
        let catalog: Catalog = response
            .json()
            .context("Nebius returned an invalid model catalog")?;
        Ok(catalog
            .data
            .into_iter()
            .map(|model| model.id)
            .filter(|id| is_chat_model(id))
            .collect())
    }

    /// Only catalog IDs leave this boundary; the key remains private.
    pub fn test(&self, kind: CredentialKind) -> Result<CredentialTest> {
        match kind {
            CredentialKind::NebiusTokenFactoryApiKey => {
                Ok(CredentialTest::NebiusModels(self.nebius_model_ids()?))
            }
            CredentialKind::NebiusSandboxProject => {
                Ok(CredentialTest::NebiusProject(self.test_nebius_project()?))
            }
            CredentialKind::ComposioScopedProjectKey => {
                let secret = self.secret(kind)?;
                let response = reqwest::blocking::Client::builder()
                    .timeout(std::time::Duration::from_secs(12))
                    .build()?
                    .get(COMPOSIO_TOOLS_URL)
                    .query(&[("limit", "1")])
                    .header("x-api-key", secret)
                    .send()
                    .context("Could not reach Composio")?;
                if !response.status().is_success() {
                    bail!(
                        "Composio rejected the scoped key or Tools read permission (HTTP {})",
                        response.status()
                    );
                }
                Ok(CredentialTest::ComposioVerified)
            }
        }
    }
}
