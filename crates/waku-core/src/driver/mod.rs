//! Local provider runtime owned by `waku-daemon`.

mod acp;
mod activity;
mod amp;
mod antigravity;
mod claude;
mod codex;
mod computer_use;
mod deepseek;
mod nebius;
mod opencode;
mod opencode2;
mod opencode2_computer_use;
mod pi;
mod solo_usage;
pub(crate) mod source_teams;
mod support;
pub(crate) mod team_antigravity;
pub(crate) mod team_apps;
pub(crate) mod team_claude;
pub(crate) mod team_codex;
mod team_completion;
pub(crate) mod team_deepseek;
pub(crate) mod team_fx;
mod team_gate;
pub(crate) mod team_grok;
pub(crate) mod team_jobs;
pub(crate) mod team_kimi;
pub(crate) mod team_omp;
pub(crate) mod team_opencode;
pub(crate) mod team_opencode2;
pub(crate) mod team_pi;
pub(crate) mod team_remote;
#[cfg(test)]
pub(crate) mod team_test_http;
pub(crate) mod team_worker;
mod title_refresh;

pub(crate) use acp::catalog_agent;
#[cfg(test)]
pub(crate) use nebius::team::run_scripted_team_assignment;
pub use nebius::team::{NativeTeamExit, NativeTeamStart, run_native_team_assignment};
pub(crate) use nebius::team::{
    append_native_team_followups, repair_native_team_checkpoint, validate_native_team_followups,
};

use std::path::PathBuf;
use std::sync::Arc;

use crossbeam_channel::{Receiver, SendError, Sender, unbounded};

use crate::computer_use::ComputerToolRequest;
use crate::model::{
    BackgroundWorkKey, DriverEvent, GoalOperation, ProviderKind, ProviderResumeCursor, RuntimeMode,
    UserInputAnswer,
};

/// Provider events remain synchronous to send from reader threads, while the
/// bounded wake channel lets the UI sleep until at least one event is ready.
/// Multiple provider writes coalesce into one wake without ever blocking the
/// provider or dropping the events themselves.
#[derive(Clone)]
pub struct DriverEventSender {
    events: Sender<DriverEvent>,
    wake: smol::channel::Sender<()>,
}

impl DriverEventSender {
    pub fn send(&self, event: DriverEvent) -> Result<(), SendError<DriverEvent>> {
        self.events.send(event)?;
        let _ = self.wake.try_send(());
        Ok(())
    }
}

pub(crate) trait DriverEventSink {
    fn send(&self, event: DriverEvent) -> Result<(), SendError<DriverEvent>>;
}

impl DriverEventSink for DriverEventSender {
    fn send(&self, event: DriverEvent) -> Result<(), SendError<DriverEvent>> {
        DriverEventSender::send(self, event)
    }
}

#[cfg(test)]
impl DriverEventSink for Sender<DriverEvent> {
    fn send(&self, event: DriverEvent) -> Result<(), SendError<DriverEvent>> {
        Sender::send(self, event)
    }
}

pub fn event_channel(
    wake: smol::channel::Sender<()>,
) -> (DriverEventSender, Receiver<DriverEvent>) {
    let (events, receiver) = unbounded();
    (DriverEventSender { events, wake }, receiver)
}

#[cfg(test)]
pub(crate) fn test_event_channel() -> (DriverEventSender, Receiver<DriverEvent>) {
    let (wake, _wakes) = smol::channel::bounded(1);
    event_channel(wake)
}

#[derive(Clone)]
pub struct DriverHandle {
    inner: Arc<dyn DriverControl>,
}

impl DriverHandle {
    pub fn from_control(control: Arc<dyn DriverControl>) -> Self {
        Self { inner: control }
    }

    pub fn prompt(&self, prompt: String) {
        self.inner.prompt(prompt);
    }

    /// Whether this transport can inject a user message into the currently
    /// running turn (steering) instead of starting a new one.
    pub fn supports_steer(&self) -> bool {
        self.inner.supports_steer()
    }

    pub fn steer(&self, prompt: String) {
        self.inner.steer(prompt);
    }

    pub fn cancel(&self) {
        self.inner.cancel();
    }

    pub fn cancel_computer_use(&self) {
        self.inner.cancel_computer_use();
    }

    pub fn refresh_background_work(&self) {
        self.inner.refresh_background_work();
    }

    pub fn stop_background_work(&self, key: BackgroundWorkKey, control_id: String) {
        self.inner.stop_background_work(key, control_id);
    }

    pub fn respond(&self, request_id: String, option_id: String) {
        self.inner.respond(request_id, option_id);
    }

    pub fn respond_user_input(&self, request_id: String, answers: Vec<UserInputAnswer>) {
        self.inner.respond_user_input(request_id, answers);
    }

    /// Read or mutate the provider-persisted thread goal. Outcomes arrive
    /// asynchronously as `DriverEvent::GoalUpdated` or `DriverEvent::Error`.
    pub fn goal(&self, operation: GoalOperation) {
        self.inner.goal(operation);
    }

    pub fn run_computer_tool(&self, request: ComputerToolRequest) {
        self.inner.run_computer_tool(request);
    }

    pub fn reject_computer_tool(&self, request: ComputerToolRequest, reason: String) {
        self.inner.reject_computer_tool(request, reason);
    }

    pub fn apply_options(&self, options: SessionOptions) -> bool {
        self.inner.apply_options(options)
    }

    pub fn rollback(&self, turns: usize) -> anyhow::Result<Option<ProviderResumeCursor>> {
        self.inner.rollback(turns)
    }

    pub fn fork(&self, turns_to_remove: usize) -> anyhow::Result<ProviderResumeCursor> {
        self.inner.fork(turns_to_remove)
    }
}

pub trait DriverControl: Send + Sync {
    fn prompt(&self, prompt: String);
    fn supports_steer(&self) -> bool {
        false
    }
    /// Deliver a steering message to the running turn. Implementations report
    /// the outcome asynchronously through `DriverEvent::SteerAccepted` or
    /// `DriverEvent::SteerRejected`.
    fn steer(&self, _prompt: String) {}
    fn cancel(&self);
    fn cancel_computer_use(&self) {}
    fn refresh_background_work(&self) {}
    fn stop_background_work(&self, _key: BackgroundWorkKey, _control_id: String) {}
    fn respond(&self, request_id: String, option_id: String);
    fn respond_user_input(&self, _request_id: String, _answers: Vec<UserInputAnswer>) {}
    /// Providers without persisted goals ignore the request; the UI only
    /// offers goal controls where the provider reports one.
    fn goal(&self, _operation: GoalOperation) {}
    fn run_computer_tool(&self, _request: ComputerToolRequest) {}
    fn reject_computer_tool(&self, _request: ComputerToolRequest, _reason: String) {}
    /// Applies changed turn options to the live session, returning whether the
    /// transport could do it without being restarted. A `false` answer is the
    /// driver asking to be torn down and recreated with the new options.
    fn apply_options(&self, _options: SessionOptions) -> bool {
        false
    }
    fn rollback(&self, turns: usize) -> anyhow::Result<Option<ProviderResumeCursor>>;
    fn fork(&self, _turns_to_remove: usize) -> anyhow::Result<ProviderResumeCursor> {
        anyhow::bail!("conversation forking is not supported by this provider transport")
    }
}

pub struct DriverStartOptions {
    pub binary: PathBuf,
    /// The chosen account's own folder; `None` is the harness's own login.
    pub account_home: Option<PathBuf>,
    pub cwd: PathBuf,
    pub mode: RuntimeMode,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub service_tier: Option<String>,
    pub context_window: Option<String>,
    pub agent_preset: Option<String>,
    pub computer_use_enabled: bool,
    pub provider_cursor: Option<ProviderResumeCursor>,
}
pub(crate) use source_teams::WorkspaceContext;

/// The subset of `DriverStartOptions` a user can change without starting a new
/// task. Transports that carry these per turn can absorb a change in place;
/// the rest have to be restarted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionOptions {
    pub mode: RuntimeMode,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub service_tier: Option<String>,
    pub context_window: Option<String>,
}

pub(crate) fn start_local(
    provider: ProviderKind,
    options: DriverStartOptions,
    events: DriverEventSender,
) -> anyhow::Result<DriverHandle> {
    start_local_with_workspace(provider, options, events, None)
}
pub(crate) fn start_local_with_workspace(
    provider: ProviderKind,
    mut options: DriverStartOptions,
    events: DriverEventSender,
    workspace: Option<WorkspaceContext>,
) -> anyhow::Result<DriverHandle> {
    crate::command_env::validate_working_directory(&options.cwd)?;
    // Computer Use is experimental, so release builds never start its helper
    // whatever a client, a migrated state file, or an environment variable
    // asks for. Every driver reads the clamped flag, which also means only
    // debug builds register the REPL server's Cua bridge or attach the skill.
    options.computer_use_enabled =
        crate::computer_use::resolve_enabled(options.computer_use_enabled);
    // Only these report tokens without Ion's tools attached.
    let workspace = workspace.filter(|context| {
        !context.usage_only
            || matches!(
                provider,
                ProviderKind::Claude | ProviderKind::Codex | ProviderKind::OpenCode
            )
    });
    let inner: Arc<dyn DriverControl> = match provider {
        ProviderKind::Antigravity => Arc::new(
            antigravity::AntigravityDriver::start_with_workspace(options, events, workspace)?,
        ),
        ProviderKind::Nebius => Arc::new(nebius::NebiusDriver::start_with_workspace(
            options, events, workspace,
        )?),
        ProviderKind::Codex => Arc::new(codex::CodexDriver::start_with_workspace(
            options, events, workspace,
        )?),
        ProviderKind::Pi => Arc::new(pi::PiDriver::start_with_workspace(
            pi::PiFlavor::Pi,
            options,
            events,
            workspace,
        )?),
        ProviderKind::OhMyPi => Arc::new(pi::PiDriver::start_with_workspace(
            pi::PiFlavor::OhMyPi,
            options,
            events,
            workspace,
        )?),
        // Cursor, Fx, Grok, and Kimi Code all serve a long-lived ACP session,
        // which is the only way their Supervised mode can actually ask the user
        // rather than silently forcing or denying.
        ProviderKind::Cursor | ProviderKind::Fx | ProviderKind::Grok | ProviderKind::Kimi => {
            Arc::new(acp::AcpDriver::start_with_workspace(
                provider, options, events, workspace,
            )?)
        }
        ProviderKind::DeepSeek => Arc::new(deepseek::DeepSeekDriver::start_with_workspace(
            options, events, workspace,
        )?),
        // OpenCode's own server is its real API, and it is what exposes
        // interactive permission requests.
        ProviderKind::OpenCode => Arc::new(opencode::OpenCodeDriver::start_with_workspace(
            options, events, workspace,
        )?),
        // OpenCode 2 is not a per-workspace server: one adopted background
        // service carries every workspace, and every Waku task rides its one
        // event stream.
        ProviderKind::OpenCode2 => Arc::new(opencode2::OpenCode2Driver::start_with_workspace(
            options, events, workspace,
        )?),
        // Claude serves a realtime stream of user messages on stdin â€” the same
        // transport the Agent SDK drives â€” which is what lets its Supervised
        // mode ask rather than decide alone.
        ProviderKind::Claude => Arc::new(claude::ClaudeDriver::start_with_workspace(
            options, events, workspace,
        )?),
        // Amp reads newline-delimited user messages on stdin and stays alive
        // until stdin closes, so it too serves the whole conversation.
        ProviderKind::Amp => Arc::new(amp::AmpDriver::start_with_workspace(
            options, events, workspace,
        )?),
    };
    Ok(DriverHandle { inner })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_events_coalesce_wakes_without_dropping_payloads() {
        let (wake, wakes) = smol::channel::bounded(1);
        let (events, received) = event_channel(wake);

        events.send(DriverEvent::TextDelta("one".into())).unwrap();
        events.send(DriverEvent::TextDelta("two".into())).unwrap();

        assert_eq!(wakes.try_recv(), Ok(()));
        assert!(matches!(
            wakes.try_recv(),
            Err(smol::channel::TryRecvError::Empty)
        ));
        assert!(matches!(received.try_recv(), Ok(DriverEvent::TextDelta(text)) if text == "one"));
        assert!(matches!(received.try_recv(), Ok(DriverEvent::TextDelta(text)) if text == "two"));
    }
}
