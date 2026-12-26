//! Work one computer does for another. The computer that asks sends the
//! project's files and an agent; the other one runs the agent in its own copy,
//! keeps the conversation, and hands back what changed. It goes on when the
//! connection ends, so whoever asked can sleep and collect the result later.
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::control::AgentProfile;

/// Files travel in parts of at most this many bytes.
pub const PART: usize = 4 * 1024 * 1024;
/// The most one errand may bring along or hand back.
pub const MAX_FILES: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Errand {
    /// Also the conversation's id, on both computers.
    pub id: Uuid,
    /// Chosen by whoever asks, to follow the work from its first word.
    pub runtime_id: Uuid,
    pub project_id: Uuid,
    pub project_name: String,
    /// The state of the files to start from.
    pub commit: String,
    /// Where the project is inside its repository; empty at its root.
    pub folder: String,
    pub agent: AgentProfile,
    pub title: String,
    pub prompt: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ErrandRequest {
    /// Which state of this project is there already?
    Known {
        project_id: Uuid,
    },
    /// One part of the files, in Base64. Parts arrive in order.
    Receive {
        id: Uuid,
        offset: u64,
        data: String,
    },
    Start {
        errand: Box<Errand>,
    },
    Look {
        id: Uuid,
    },
    Stop {
        id: Uuid,
    },
    /// Get what the agent changed ready to be taken.
    Pack {
        id: Uuid,
    },
    Take {
        id: Uuid,
        offset: u64,
    },
    /// Remove its files. The conversation stays there to read.
    Forget {
        id: Uuid,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ErrandState {
    Working,
    Done {
        answer: String,
    },
    Failed {
        reason: String,
    },
    /// Nothing is known about it, for example because that computer restarted.
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ErrandReply {
    Known {
        commit: Option<String>,
    },
    Ok,
    State {
        state: ErrandState,
    },
    /// `None` when the agent changed nothing.
    Packed {
        commit: Option<String>,
        size: u64,
    },
    Part {
        data: String,
    },
}
