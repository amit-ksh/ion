//! Owner-reviewed content cleanup. Publications and provenance remain immutable.
use crate::control::Artifact;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactRetentionQuery {
    pub project_id: Option<Uuid>,
    pub task_id: Option<Uuid>,
    pub after: Option<Uuid>,
    pub limit: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ArtifactRetentionState {
    Retained,
    Protected,
    CleanupPending,
    Cleaned,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactRetentionItem {
    pub artifact: Artifact,
    pub state: ArtifactRetentionState,
    pub reason: Option<String>,
    pub cleanup_request: Option<Uuid>,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactRetentionPage {
    pub items: Vec<ArtifactRetentionItem>,
    pub next: Option<Uuid>,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactCleanupRequest {
    pub request_id: Uuid,
    pub expected: Artifact,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactCleanupReceipt {
    pub request_id: Uuid,
    pub artifact_id: Uuid,
    pub bytes: u64,
    pub cleaned_at: u64,
}
