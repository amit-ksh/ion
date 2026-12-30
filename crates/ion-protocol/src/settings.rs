use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::computer_use::ComputerAppGrant;
use crate::model::ProviderKind;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(default)]
pub struct DaemonSettings {
    pub computer_use_enabled: bool,
    pub computer_use_allowed_apps: Vec<ComputerAppGrant>,
    pub disabled_providers: Vec<ProviderKind>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub provider_binary_overrides: HashMap<ProviderKind, String>,
    /// Extra sign-ins, by the folder each harness keeps them in.
    pub harness_accounts: Vec<crate::accounts::HarnessAccount>,
    /// Extra model servers for Ion's own agent. Their keys are in the OS vault.
    pub model_servers: Vec<crate::model_servers::ModelServer>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for DaemonSettings {
    fn default() -> Self {
        Self {
            computer_use_enabled: false,
            computer_use_allowed_apps: Vec::new(),
            disabled_providers: Vec::new(),
            provider_binary_overrides: HashMap::new(),
            harness_accounts: Vec::new(),
            model_servers: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
}

/// Where a debug build keeps everything it saves, when a test must not share
/// the developer's own settings and tasks. Released builds ignore it.
pub fn debug_data() -> Option<PathBuf> {
    cfg!(debug_assertions)
        .then(|| std::env::var_os("ION_DEBUG_DATA"))
        .flatten()
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
}

impl DaemonSettings {
    pub fn default_path() -> PathBuf {
        if let Some(folder) = debug_data() {
            return folder.join("daemon-settings.json");
        }
        dirs::home_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join(crate::identity::HOME_FOLDER)
            .join("settings.json")
    }

    pub fn discard_legacy_app_keys(&mut self) {
        for key in ["analytics_enabled", "favorite_models", "theme", "language"] {
            self.extra.remove(key);
        }
    }
}
