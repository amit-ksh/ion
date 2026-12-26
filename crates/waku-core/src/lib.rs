#![recursion_limit = "256"]

//! Waku's daemon-side core.
//!
//! Provider, database, filesystem, and Git implementations live here, behind
//! the transport-neutral contract in `waku-protocol`. Client applications
//! intentionally depend on `waku-client` instead of this crate.

rust_i18n::i18n!("../../locales", fallback = "en");

macro_rules! tr {
    ($key:expr) => {
        crate::i18n::translate($key)
    };
    ($key:expr, $($args:tt)*) => {
        rust_i18n::t!($key, $($args)*).into_owned()
    };
}

pub(crate) mod accounts;
pub mod acp_session;
pub mod amp_session;
mod assets;
pub mod attachments;
pub mod blob_store;
pub mod checkpoint;
mod claude_metadata;
pub mod claude_session;
pub mod codex_session;
pub mod command_env;
pub mod composer_complete;
pub mod computer_use;
pub mod control;
mod delivery;
mod errand_files;
pub(crate) use waku_credentials as credentials;
pub mod cursor_session;
pub mod daemon;
pub mod deepseek_pool;
pub mod deepseek_session;
pub mod driver;
mod frontmatter;
pub mod git_branch;
pub mod git_commit;
pub mod grok_session;
pub mod harness_worker;
mod http_wire;
pub mod i18n;
pub mod identity;
pub mod kimi_session;
mod kits;
pub mod model;
pub mod model_catalog;
mod model_servers;
pub mod native_team_hook;
mod one_shot;
pub mod opencode2_api;
pub mod opencode2_service;
pub mod opencode2_session;
pub mod opencode_pool;
pub mod opencode_session;
mod outreach;
pub mod persistence;
pub mod pi_session;
mod project_folder;
pub mod projectless;
mod readiness;
pub mod settings;
pub mod skills;
mod slash_command_catalog;
pub mod speech;
mod team_process;
mod team_runtime;
pub mod teams;
pub mod terminal;
pub mod theme;
pub mod usage;
pub mod usage_history;
pub(crate) mod usage_ledger;
mod workflow_library;
pub mod workspace;
pub mod worktree;

mod edit_text;
mod fs_ext;
mod protocol;
mod server;

pub use protocol::{
    APP_EXECUTABLE_ENV, ClientMessage, Command, DAEMON_ADDRESS_ENV, DAEMON_TOKEN_ENV, DaemonReady,
    PROTOCOL_VERSION, ReplayCursor, Request, ResponseOutcome, ResponsePayload, RpcError,
    SequencedEvent, ServerMessage, WireComputerToolRequest, WireDriverEvent,
    WireDriverStartOptions, WireSessionOptions,
};
pub use server::{Backend, EventSink, RuntimePublisher, ServerOptions, serve};
pub use settings::{DaemonSettings, DaemonSettingsStore};
pub use workspace::{WorkspaceOperation, WorkspaceResult};

pub mod routine_schedule;
