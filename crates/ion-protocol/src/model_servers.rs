//! Model servers for Ion's own agent: any address that speaks the common
//! OpenAI-compatible API, including one on this computer that costs nothing.
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelServer {
    pub id: Uuid,
    pub name: String,
    /// The API root, such as `http://localhost:11434/v1`.
    pub base_url: String,
    /// Models to offer when the server cannot list its own.
    #[serde(default)]
    pub models: Vec<String>,
    /// How much text a model can hold, when the server does not say.
    #[serde(default)]
    pub context_tokens: Option<u64>,
    /// Set by the daemon when the OS vault holds a key for this server.
    #[serde(default)]
    pub has_key: bool,
}

/// A key on its way to the daemon's OS vault. It never appears in logs, and
/// nothing sends it back.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(transparent)]
pub struct SecretText(pub String);
impl std::fmt::Debug for SecretText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SecretText(hidden)")
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelServerStatus {
    pub server: ModelServer,
    /// What the server offers now, or why it could not be reached.
    pub models: Vec<String>,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_never_printed() {
        let key = SecretText("sk-private".into());
        assert!(!format!("{key:?}").contains("private"));
        assert_eq!(serde_json::to_value(&key).unwrap(), "sk-private");
    }
}
