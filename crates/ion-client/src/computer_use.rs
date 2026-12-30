//! Client-side Computer Use presentation data.

pub use ion_protocol::computer_use::*;

#[derive(Clone, Debug)]
pub struct PendingComputerApproval {
    pub request: ComputerToolRequest,
    pub target: ComputerTarget,
    pub sensitive: bool,
}

pub fn helper_display_name() -> String {
    format!("{} Computer Use", ion_protocol::identity::APP_NAME)
}
