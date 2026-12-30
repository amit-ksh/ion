//! Shared application identity used by the daemon and desktop client.
//! `build.rs` picks the values.

/// The name of this build, also used for its data folder.
pub const APP_NAME: &str = env!("ION_APP_NAME");
pub const APP_ID: &str = env!("ION_APP_ID");
pub const DATA_DIRECTORY_NAME: &str = APP_NAME;
/// The folder in the user's home for settings, task folders and worktrees.
pub const HOME_FOLDER: &str = env!("ION_HOME_FOLDER");

/// Set for a second app beside the normal one. It never updates itself.
pub const EDITION: Option<&str> = if env!("ION_BUILD_EDITION").is_empty() {
    None
} else {
    Some(env!("ION_BUILD_EDITION"))
};

/// Customer-facing name.
pub const PUBLIC_NAME: &str = if EDITION.is_some() { APP_NAME } else { "ion" };
