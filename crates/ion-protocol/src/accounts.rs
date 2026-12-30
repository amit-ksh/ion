//! Extra sign-ins for one harness, such as a work and a personal Claude plan.
//! Ion remembers which folder a harness keeps each login in. It never stores
//! or sends the login itself.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::model::ProviderKind;

/// Harnesses that can keep separate logins in separate folders.
pub const ACCOUNT_PROVIDERS: [ProviderKind; 2] = [ProviderKind::Claude, ProviderKind::Codex];

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HarnessAccount {
    pub id: Uuid,
    pub provider: ProviderKind,
    pub name: String,
    /// The harness's own configuration folder on the computer that runs it.
    pub directory: PathBuf,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HarnessAccountStatus {
    /// `None` is the login the harness uses on its own.
    pub id: Option<Uuid>,
    pub provider: ProviderKind,
    pub name: String,
    pub directory: PathBuf,
    /// Who is signed in, when the harness records it.
    pub email: Option<String>,
    pub signed_in: bool,
    /// The harness's own sign-in is open and waiting for the browser.
    pub signing_in: bool,
    pub sign_in_error: Option<String>,
}

/// A folder on this computer that already holds a login Ion does not list yet.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HarnessAccountSuggestion {
    pub provider: ProviderKind,
    pub directory: PathBuf,
    pub email: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HarnessAccounts {
    pub accounts: Vec<HarnessAccountStatus>,
    pub suggestions: Vec<HarnessAccountSuggestion>,
}
