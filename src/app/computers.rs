//! Other computers the user can work on. Each opens in a window of its own,
//! connected to the daemon there, so every task stays on one computer.
use std::collections::HashMap;
use std::sync::Arc;

use gpui::AnyWindowHandle;
use waku_client::DaemonSupervisor;
use waku_client::accounts::HarnessAccountStatus;
use waku_client::computers::{self, Computer, Found, HostKeys, Link, Machine, NotStarted};

use super::workspace_control::form_select;
use super::*;
use crate::model::ProviderProbe;

/// The computer a window belongs to; `None` in [`Waku::remote`] is this one.
#[derive(Clone)]
pub struct RemoteComputer {
    pub computer: Computer,
    pub link: Arc<Link>,
    pub machine: Machine,
}

/// Everything a window needs from its daemon, read before the window exists.
/// Another computer may be slow to answer, and a window must never wait.
pub struct Opening {
    pub daemon: DaemonSupervisor,
    pub remote: Option<RemoteComputer>,
    pub(super) store: StateStore,
    pub(super) state: PersistedState,
    pub(super) draft_store: ComposerDraftStore,
    pub(super) drafts: waku_client::persistence::ComposerDrafts,
}
impl Opening {
    pub fn load(daemon: DaemonSupervisor, remote: Option<RemoteComputer>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let store = match &remote {
            Some(remote) => StateStore::for_computer(daemon.clone(), remote.computer.id),
            None => StateStore::remote(daemon.clone()),
        };
        let draft_store = ComposerDraftStore::remote(daemon.clone());
        let drafts = draft_store.load().unwrap_or_default();
        let state = store.load_or_fresh(cwd);
        Self {
            daemon,
            remote,
            store,
            state,
            draft_store,
            drafts,
        }
    }
}

/// Which window shows which computer, so a second one is never opened.
#[derive(Default)]
struct OpenWindows(HashMap<Option<Uuid>, AnyWindowHandle>);
impl gpui::Global for OpenWindows {}

pub fn remember_window(computer: Option<Uuid>, window: AnyWindowHandle, cx: &mut App) {
    cx.default_global::<OpenWindows>()
        .0
        .insert(computer, window);
}
/// Bring a computer's window to the front. False when it has none.
fn show_window(computer: Option<Uuid>, cx: &mut App) -> bool {
    let Some(window) = cx.default_global::<OpenWindows>().0.get(&computer).copied() else {
        return false;
    };
    if !cx.windows().contains(&window) {
        cx.default_global::<OpenWindows>().0.remove(&computer);
        return false;
    }
    // The caller may be drawing that very window; act once it is done.
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        cx.activate(true);
    });
    true
}
/// What the open window of another computer last knew about it.
#[derive(Default)]
struct Overviews(HashMap<Uuid, Vec<String>>);
impl gpui::Global for Overviews {}

fn overview_of(computer: Uuid, cx: &App) -> Vec<String> {
    let open = cx
        .try_global::<OpenWindows>()
        .and_then(|windows| windows.0.get(&Some(computer)))
        .is_some_and(|window| cx.windows().contains(window));
    cx.try_global::<Overviews>()
        .filter(|_| open)
        .and_then(|overviews| overviews.0.get(&computer).cloned())
        .unwrap_or_default()
}

/// A new task the user moves to another computer: its words, and where that
/// computer gets the code. Files, sign-ins and keys stay behind.
struct Handover {
    origin: waku_client::ProjectOrigin,
    text: String,
    from: WeakEntity<Waku>,
}
/// Give a computer's open window the task it should start with.
fn hand_over(computer: Option<Uuid>, handover: Handover, cx: &mut App) {
    let window = cx.default_global::<OpenWindows>().0.get(&computer).copied();
    let Some(window) = window.and_then(|window| window.downcast::<Waku>()) else {
        return;
    };
    cx.defer(move |cx| {
        let _ = window.update(cx, |waku, _, cx| waku.receive_task(handover, cx));
    });
}
/// Open the task a notification is about, in the window that owns it.
pub fn open_notified_task(task: Uuid, cx: &mut App) {
    let windows: Vec<_> = cx
        .default_global::<OpenWindows>()
        .0
        .values()
        .copied()
        .collect();
    for window in windows {
        let Some(window) = window.downcast::<Waku>() else {
            continue;
        };
        let found = window.update(cx, |waku, window, cx| {
            let found = waku.state.sessions.iter().any(|s| s.id == task);
            if found {
                waku.open_task_from_notification(task, cx);
                window.activate_window();
                cx.activate(true);
            }
            found
        });
        if found.unwrap_or(false) {
            return;
        }
    }
}

/// How far opening one computer has come.
enum Step {
    Working(String),
    /// First contact: compare the fingerprints, then trust them.
    Trust(HostKeys),
    Install(Machine),
    /// Another version runs there; replacing it ends its work.
    Replace(Machine),
    Failed(String),
}
pub(super) struct ComputersUi {
    list: Vec<Computer>,
    loaded: bool,
    error: Option<String>,
    adding: bool,
    name: Entity<TextInput>,
    address: Entity<TextInput>,
    port: Entity<TextInput>,
    /// A folder or Git address on the computer of this window.
    project: Entity<TextInput>,
    adding_project: bool,
    steps: HashMap<Uuid, Step>,
    machines: HashMap<Uuid, Machine>,
    /// New tasks that wait for their computer's window to open.
    handovers: HashMap<Uuid, Handover>,
    moving: bool,
    /// What this window last showed about its own connection.
    trouble: Option<String>,
}
impl ComputersUi {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let mut input = |text: String| cx.new(|cx| TextInput::new(window, cx).placeholder(text));
        Self {
            list: Vec::new(),
            loaded: false,
            error: None,
            adding: false,
            name: input(tr!("computers.name_placeholder")),
            address: input("me@server.example".into()),
            port: input("22".into()),
            project: input("~/code/app  ·  git@github.com:me/app.git".into()),
            adding_project: false,
            steps: HashMap::new(),
            machines: HashMap::new(),
            handovers: HashMap::new(),
            moving: false,
            trouble: None,
        }
    }
}

fn build() -> String {
    computers::build(env!("CARGO_PKG_VERSION"))
}
const ARCHIVE_LIMIT: u64 = 512 * 1024 * 1024;
/// The published daemon for a computer, checked against its published hash.
fn download_daemon(machine: &Machine) -> anyhow::Result<Vec<u8>> {
    use anyhow::Context as _;
    use std::io::Read as _;
    // For development, and for computers no release was built for.
    if let Some(path) = std::env::var_os("ION_REMOTE_DAEMON") {
        return std::fs::read(path).context("The file in ION_REMOTE_DAEMON could not be read");
    }
    let target = machine.target().with_context(|| {
        format!(
            "Ion has no version for {} on {}",
            machine.system, machine.machine
        )
    })?;
    let address = format!(
        "https://github.com/amit-ksh/ion/releases/download/v{}/ion-daemon-{target}.tar.gz",
        env!("CARGO_PKG_VERSION")
    );
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(600))
        .build()?;
    let get = |address: &str| -> anyhow::Result<Vec<u8>> {
        let response = client.get(address).send()?;
        anyhow::ensure!(
            response.status() != reqwest::StatusCode::NOT_FOUND,
            "This version of Ion has no published download for {target} yet"
        );
        let mut bytes = Vec::new();
        response
            .error_for_status()?
            .take(ARCHIVE_LIMIT)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let expected = String::from_utf8(get(&format!("{address}.sha256"))?)?;
    let bytes = get(&address)?;
    anyhow::ensure!(
        expected.split_whitespace().next() == Some(sha256_hex(&bytes).as_str()),
        "The download is damaged. Try again"
    );
    Ok(bytes)
}
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What the user agreed to before this attempt.
#[derive(Clone)]
enum Allowed {
    Look,
    Trust(HostKeys),
    Install(Machine),
    Replace(Machine),
}
enum Reached {
    Ask(Step, Option<Machine>),
    Open(Box<Opening>, Option<Machine>),
}
/// Go as far as the user's permission reaches. Blocking.
fn reach(computer: &Computer, allowed: Allowed) -> anyhow::Result<Reached> {
    let build = build();
    if let Allowed::Trust(keys) = &allowed {
        computers::trust(keys)?;
    }
    let machine = match allowed {
        Allowed::Look | Allowed::Trust(_) => match computers::inspect(computer, &build)? {
            Found::UnknownHost(keys) => return Ok(Reached::Ask(Step::Trust(keys), None)),
            Found::Ready(machine) => {
                let step = match &machine.running {
                    Some(running) if *running != build => Some(Step::Replace(machine.clone())),
                    None if !machine.installed => Some(Step::Install(machine.clone())),
                    _ => None,
                };
                if let Some(step) = step {
                    return Ok(Reached::Ask(step, Some(machine)));
                }
                machine
            }
        },
        Allowed::Install(machine) | Allowed::Replace(machine) => {
            if !machine.installed {
                computers::install(computer, &machine, &build, download_daemon(&machine)?)?;
            }
            // Only now is anything there stopped: a failed download costs nothing.
            if machine.running.is_some() {
                computers::stop(computer, &machine)?;
            }
            machine
        }
    };
    match computers::connect(computer, &machine, &build) {
        Ok((daemon, link)) => {
            // From now on agents may be sent there without a window.
            computers::mark_ready(computer.id, &build)?;
            let remote = RemoteComputer {
                computer: computer.clone(),
                link,
                machine: machine.clone(),
            };
            let opening = Opening::load(daemon, Some(remote));
            Ok(Reached::Open(Box::new(opening), Some(machine)))
        }
        // It changed since the look above, so ask again.
        Err(error) => match error.downcast_ref::<NotStarted>() {
            Some(NotStarted::NotInstalled) => {
                let machine = Machine {
                    installed: false,
                    ..machine
                };
                Ok(Reached::Ask(Step::Install(machine), None))
            }
            Some(NotStarted::OtherBuild(other)) => {
                let machine = Machine {
                    running: Some(other.clone()),
                    ..machine
                };
                Ok(Reached::Ask(Step::Replace(machine), None))
            }
            None => Err(error),
        },
    }
}

impl Waku {
    pub(super) fn load_computers(&mut self, cx: &mut Context<Self>) {
        self.change_computers(computers::load, cx);
        if self.remote.is_some() {
            self.ensure_accounts(cx);
        }
    }
    /// Read or change the saved list, off the UI thread.
    fn change_computers(
        &mut self,
        work: impl FnOnce() -> anyhow::Result<Vec<Computer>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            let _ = this.update(cx, |this, cx| {
                let ui = &mut this.computers;
                ui.loaded = true;
                match result {
                    Ok(list) => {
                        ui.list = list;
                        ui.adding = false;
                        ui.error = None;
                    }
                    Err(error) => ui.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn save_computer(&mut self, cx: &mut Context<Self>) {
        let ui = &self.computers;
        let text = |input: &Entity<TextInput>| input.read(cx).content().trim().to_owned();
        let port = text(&ui.port);
        let computer = match port.parse::<u16>() {
            _ if port.is_empty() => Computer::new(&text(&ui.name), &text(&ui.address), None),
            Ok(port) => Computer::new(&text(&ui.name), &text(&ui.address), Some(port)),
            Err(_) => Err(anyhow::anyhow!(tr!("computers.port_invalid"))),
        };
        match computer {
            Ok(computer) => self.change_computers(move || computers::add(computer), cx),
            Err(error) => {
                self.computers.error = Some(format!("{error:#}"));
                cx.notify();
            }
        }
    }
    fn open_computer(&mut self, computer: Computer, allowed: Allowed, cx: &mut Context<Self>) {
        let id = computer.id;
        if matches!(self.computers.steps.get(&id), Some(Step::Working(_))) {
            return;
        }
        if show_window(Some(id), cx) {
            if let Some(handover) = self.waiting_handover(id, cx) {
                hand_over(Some(id), handover, cx);
            }
            return;
        }
        let doing = match &allowed {
            Allowed::Install(_) | Allowed::Replace(_) => tr!("computers.installing"),
            Allowed::Look | Allowed::Trust(_) => tr!("computers.connecting"),
        };
        self.computers.steps.insert(id, Step::Working(doing));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { smol::unblock(move || reach(&computer, allowed)).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.computers.steps.remove(&id);
                let (step, machine) = match result {
                    Ok(Reached::Ask(step, machine)) => (Some(step), machine),
                    Ok(Reached::Open(opening, machine)) => {
                        // It is ready to work without a window from now on.
                        this.change_computers(computers::load, cx);
                        let handover = this.waiting_handover(id, cx);
                        cx.defer(move |cx| {
                            if let Err(error) = crate::open_window(cx, *opening) {
                                eprintln!("could not open the computer's window: {error:#}");
                            } else if let Some(handover) = handover {
                                hand_over(Some(id), handover, cx);
                            }
                        });
                        (None, machine)
                    }
                    Err(error) => (Some(Step::Failed(format!("{error:#}"))), None),
                };
                if let Some(step) = step {
                    // The answer may be needed after a choice in the sidebar.
                    this.computers.steps.insert(id, step);
                    this.open_settings_page(SettingsPage::Daemon, cx);
                }
                if let Some(machine) = machine {
                    this.computers.machines.insert(id, machine);
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// The task waiting for a computer, unless it was changed or sent meanwhile.
    fn waiting_handover(&mut self, computer: Uuid, cx: &App) -> Option<Handover> {
        let handover = self.computers.handovers.remove(&computer)?;
        (self.composer.read(cx).content(cx) == handover.text).then_some(handover)
    }
    /// Every computer but the one this window works on; `None` is this one.
    pub(super) fn other_computers(&self) -> Vec<(Option<Computer>, String)> {
        let here = self.remote.as_ref().map(|remote| remote.computer.id);
        // Without a computer of its own, the daemon's address came from the
        // environment, and there is no window to go back to.
        if here.is_none() && self.daemon.is_remote() {
            return Vec::new();
        }
        let this = here.map(|_| (None, tr!("computers.this_computer")));
        let others = self
            .computers
            .list
            .iter()
            .filter(|computer| Some(computer.id) != here)
            .map(|computer| (Some(computer.clone()), computer.name.clone()));
        this.into_iter().chain(others).collect()
    }
    /// Computers this one can give an agent's work to, and whether a person
    /// has set them up for this version.
    pub(super) fn helping_computers(&self) -> Vec<(Uuid, String, bool)> {
        if self.remote.is_some() || self.daemon.is_remote() {
            return Vec::new();
        }
        let build = build();
        self.computers
            .list
            .iter()
            .map(|computer| {
                let ready = computer.ready.as_ref() == Some(&build);
                (computer.id, computer.name.clone(), ready)
            })
            .collect()
    }
    /// Where an agent works, for its card and its form.
    pub(super) fn workplace(&self, computer: Option<Uuid>) -> String {
        match computer {
            None => "This computer".into(),
            Some(id) => self
                .computers
                .list
                .iter()
                .find(|computer| computer.id == id)
                .map_or_else(
                    || "A removed computer".into(),
                    |computer| computer.name.clone(),
                ),
        }
    }
    /// Say so at once when a chosen computer still needs its first visit.
    pub(super) fn check_workplace(&mut self, computer: Option<Uuid>) {
        let waiting = computer.and_then(|id| {
            self.helping_computers()
                .into_iter()
                .find(|(other, _, ready)| *other == id && !ready)
        });
        if let Some((_, name, _)) = waiting {
            self.show_toast(format!(
                "Open {name} once under Settings, {}. Then agents can work there",
                tr!("settings.daemon")
            ));
        }
    }
    /// Start the task being written on another computer instead. Its words go
    /// there, and the code comes from the project's shared Git address.
    pub(super) fn start_elsewhere(&mut self, target: Option<Computer>, cx: &mut Context<Self>) {
        let Some(project_id) = self.state.selected_project else {
            return;
        };
        if self.computers.moving {
            return;
        }
        if !self.composer_attachments.is_empty() {
            self.show_toast(tr!("computers.move_attachments"));
            cx.notify();
            return;
        }
        self.computers.moving = true;
        let daemon = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let origin = cx
                .background_executor()
                .spawn(smol::unblock(move || project_origin(&daemon, project_id)))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.computers.moving = false;
                match origin {
                    Ok(Some(origin)) => {
                        let handover = Handover {
                            origin,
                            text: this.composer.read(cx).content(cx).to_owned(),
                            from: cx.entity().downgrade(),
                        };
                        match target {
                            Some(computer) => {
                                this.computers.handovers.insert(computer.id, handover);
                                this.open_computer(computer, Allowed::Look, cx);
                            }
                            None if show_window(None, cx) => hand_over(None, handover, cx),
                            None => {}
                        }
                    }
                    Ok(None) => this.show_toast(tr!("computers.move_no_address")),
                    Err(error) => this.show_toast(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// Continue here with a task that was written in another computer's window.
    fn receive_task(&mut self, handover: Handover, cx: &mut Context<Self>) {
        let Handover { origin, text, from } = handover;
        let sent = text.clone();
        self.computers.error = None;
        self.show_success_toast(tr!("computers.move_getting_code"));
        cx.notify();
        let daemon = self.daemon.client();
        let projects: Vec<_> = self
            .state
            .projects
            .iter()
            .filter(|project| !project.is_projectless())
            .map(|project| (project.id, project.path.clone()))
            .collect();
        let address = origin.address.clone();
        cx.spawn(async move |this, cx| {
            let folder = cx
                .background_executor()
                .spawn(smol::unblock(move || {
                    // Its own copy, wherever that is, comes before a new clone.
                    for (id, path) in projects {
                        let found = project_origin(&daemon, id).ok().flatten();
                        if found.is_some_and(|found| found.address == address) {
                            return Ok(path);
                        }
                    }
                    let source = address;
                    match daemon.request(
                        Uuid::nil(),
                        Uuid::nil(),
                        waku_client::Command::PrepareProject { source },
                    )? {
                        waku_client::ResponsePayload::ProjectFolder { path } => Ok(path),
                        _ => anyhow::bail!(tr!("computers.project_failed")),
                    }
                }))
                .await;
            let done = this.update(cx, |this, cx| {
                let done = match folder {
                    Ok(path) => {
                        this.hide_toast();
                        this.settings_page = None;
                        this.open_project_folder(path, cx);
                        let written = this.composer.read(cx).content(cx).trim().to_owned();
                        // A draft that was already here stays above the new one.
                        let text = if written.is_empty() || written == text.trim() {
                            text
                        } else {
                            format!("{written}\n\n{text}")
                        };
                        this.composer
                            .update(cx, |input, cx| input.set_content(text, cx));
                        this.capture_and_save_current_composer_draft(cx);
                        if origin.unshared {
                            this.show_toast(tr!("computers.move_unshared"));
                        }
                        true
                    }
                    Err(error) => {
                        this.hide_toast();
                        this.computers.project.update(cx, |input, cx| {
                            input.set_content(origin.address.clone(), cx)
                        });
                        this.ask_remote_project(cx);
                        this.show_toast(format!("{error:#}"));
                        false
                    }
                };
                cx.notify();
                done
            });
            // Only now can the first window let go of its words.
            if done.unwrap_or(false) {
                let _ = from.update(cx, |from, cx| {
                    if from.composer.read(cx).content(cx) == sent {
                        from.composer.update(cx, |input, cx| input.clear(cx));
                        from.capture_and_save_current_composer_draft(cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Agents, sign-ins, projects and capacity of this window's computer.
    fn overview(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(remote) = &self.remote {
            let working = self.state.sessions.iter().filter(|s| s.is_busy()).count();
            lines.push(format!(
                "{} · {}",
                describe(&remote.machine),
                tr!("computers.working", count = working)
            ));
        }
        if self.provider_detection_remaining == 0 {
            lines.push(describe_agents(&self.probes, self.accounts.known()));
        }
        let projects: Vec<_> = self
            .state
            .projects
            .iter()
            .filter(|project| !project.is_projectless())
            .map(Project::display_name)
            .collect();
        lines.push(if projects.is_empty() {
            tr!("computers.no_projects")
        } else {
            tr!("computers.projects", list = projects.join(", "))
        });
        lines
    }
    /// This computer's folder picker would show the wrong files, so ask for
    /// the folder on the computer this window works on.
    pub(super) fn ask_remote_project(&mut self, cx: &mut Context<Self>) {
        self.computers.error = None;
        self.open_settings_page(SettingsPage::Daemon, cx);
    }
    fn add_remote_project(&mut self, cx: &mut Context<Self>) {
        let source = self.computers.project.read(cx).content().trim().to_owned();
        if self.computers.adding_project || source.is_empty() {
            return;
        }
        self.computers.adding_project = true;
        self.computers.error = None;
        cx.notify();
        let daemon = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || {
                        daemon.request(
                            Uuid::nil(),
                            Uuid::nil(),
                            waku_client::Command::PrepareProject { source },
                        )
                    })
                    .await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.computers.adding_project = false;
                match result {
                    Ok(waku_client::ResponsePayload::ProjectFolder { path }) => {
                        this.computers
                            .project
                            .update(cx, |input, cx| input.clear(cx));
                        this.settings_page = None;
                        this.open_project_folder(path, cx);
                    }
                    Ok(_) => this.computers.error = Some(tr!("computers.project_failed")),
                    Err(error) => this.computers.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn render_remote_project(&self, cx: &mut Context<Self>) -> AnyElement {
        let name = self.remote.as_ref().map_or_else(
            || tr!("daemon.external_title"),
            |remote| remote.computer.name.clone(),
        );
        let theme = Theme::current(cx);
        let ui = &self.computers;
        let line = |text: String, color: Hsla| {
            div()
                .text_body()
                .line_height(sp(17.0))
                .text_color(color)
                .child(SharedString::from(text))
        };
        div()
            .w_full()
            .mt(px(15.0))
            .p(px(18.0))
            .rounded(radius::LARGE)
            .bg(theme.raised)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_title()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child(tr!("computers.window_title", name = name)),
            )
            .child(line(
                tr!("computers.window_description"),
                theme.text_secondary,
            ))
            .children(
                self.overview()
                    .into_iter()
                    .map(|text| line(text, theme.text)),
            )
            .child(div().flex().child(self.control_button(
                "computer-check",
                tr!("computers.check_again"),
                cx,
                |this, _, cx| {
                    this.refresh_provider_detection(None);
                    this.refresh_accounts(cx);
                    cx.notify();
                },
            )))
            .when_some(ui.trouble.clone(), |card, trouble| {
                card.child(line(tr!("computers.unreachable"), theme.warning))
                    .child(line(trouble, theme.text_tertiary))
            })
            .child(line(tr!("computers.project"), theme.text_secondary))
            .child(TextField::new("computer-project", ui.project.clone()).w_full())
            .child(div().flex().child(self.control_button(
                "computer-project-add",
                if ui.adding_project {
                    tr!("computers.project_adding")
                } else {
                    tr!("project.add_project")
                },
                cx,
                |this, _, cx| this.add_remote_project(cx),
            )))
            .when_some(ui.error.clone(), |card, error| {
                card.child(line(error, theme.danger))
            })
            .into_any_element()
    }
    /// Show a lost connection in this window soon after it happens.
    pub(super) fn watch_computer(&self, cx: &mut Context<Self>) {
        let Some(remote) = &self.remote else { return };
        let link = Arc::downgrade(&remote.link);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let Some(trouble) = link.upgrade().map(|link| link.trouble()) else {
                    return;
                };
                let alive = this.update(cx, |this, cx| {
                    this.share_overview(cx);
                    if this.computers.trouble != trouble {
                        this.computers.trouble = trouble;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// The first window lists every computer, so tell it what changed on this one.
    fn share_overview(&self, cx: &mut Context<Self>) {
        let Some(remote) = &self.remote else { return };
        let (id, lines) = (remote.computer.id, self.overview());
        let overviews = &mut cx.default_global::<Overviews>().0;
        if overviews.get(&id) == Some(&lines) {
            return;
        }
        overviews.insert(id, lines);
        let first = cx.default_global::<OpenWindows>().0.get(&None).copied();
        if let Some(first) = first {
            cx.defer(move |cx| {
                let _ = first.update(cx, |_, window, _| window.refresh());
            });
        }
    }

    /// Where this window works, and the way to the user's other computers.
    pub(super) fn render_computer_switcher(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.remote.is_none() && self.computers.list.is_empty() {
            return None;
        }
        let theme = Theme::current(cx);
        let here = self.remote.as_ref().map(|remote| remote.computer.id);
        let label = match &self.remote {
            Some(remote) => remote.computer.name.clone(),
            None => tr!("computers.this_computer"),
        };
        let weak = cx.entity().downgrade();
        let list = self.computers.list.clone();
        let id = SharedString::from("computer-switcher");
        let menu = self.menu_handle(id.clone(), cx);
        let trouble = self.computers.trouble.is_some();
        Some(
            div()
                .flex_none()
                .mx(px(10.0))
                .pb(px(6.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(dropdown_menu(
                    form_select(id.clone(), label, &theme),
                    id,
                    &menu,
                    MenuAlign::BelowLeft,
                    move |_| {
                        let mut items = vec![
                            MenuItem::new(tr!("computers.this_computer"), |_, cx| {
                                show_window(None, cx);
                            })
                            .selected(here.is_none()),
                        ];
                        items.extend(list.iter().cloned().map(|computer| {
                            let weak = weak.clone();
                            let selected = here == Some(computer.id);
                            MenuItem::new(computer.name.clone(), move |_, cx| {
                                let computer = computer.clone();
                                let _ = weak.update(cx, |this, cx| {
                                    this.open_computer(computer, Allowed::Look, cx)
                                });
                            })
                            .selected(selected)
                        }));
                        items
                    },
                ))
                .when(trouble, |strip| {
                    strip.child(
                        div()
                            .px(px(4.0))
                            .text_body()
                            .line_height(sp(16.0))
                            .text_color(theme.warning)
                            .child(tr!("computers.unreachable")),
                    )
                })
                .into_any_element(),
        )
    }

    pub(super) fn render_computers(&self, cx: &mut Context<Self>) -> AnyElement {
        // Also when the daemon's address came from the environment.
        if self.daemon.is_remote() {
            return self.render_remote_project(cx);
        }
        let theme = Theme::current(cx);
        let ui = &self.computers;
        let line = |text: String, color: Hsla| {
            div()
                .text_body()
                .line_height(sp(17.0))
                .text_color(color)
                .child(SharedString::from(text))
        };
        let mut card = div()
            .w_full()
            .mt(px(15.0))
            .p(px(18.0))
            .rounded(radius::LARGE)
            .bg(theme.raised)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_title()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child(tr!("computers.title")),
            )
            .child(line(tr!("computers.description"), theme.text_secondary));
        for computer in &ui.list {
            let id = computer.id;
            let address = match computer.port {
                Some(port) => format!("{} · {port}", computer.address),
                None => computer.address.clone(),
            };
            let mut texts = div()
                .flex_1()
                .min_w_0()
                .child(line(computer.name.clone(), theme.text))
                .child(line(address, theme.text_tertiary));
            let overview = overview_of(id, cx);
            if overview.is_empty()
                && let Some(machine) = ui.machines.get(&id)
            {
                texts = texts.child(line(describe(machine), theme.text_secondary));
            }
            texts = texts.children(
                overview
                    .into_iter()
                    .map(|text| line(text, theme.text_secondary)),
            );
            let working = matches!(ui.steps.get(&id), Some(Step::Working(_)));
            // A step that needs an answer offers it instead of plain opening.
            let (action, allowed) = match ui.steps.get(&id) {
                Some(Step::Trust(keys)) => {
                    texts = texts
                        .child(line(tr!("computers.trust"), theme.text_secondary))
                        .children(
                            keys.fingerprints
                                .iter()
                                .map(|print| line(print.clone(), theme.text)),
                        );
                    (tr!("computers.trust_action"), Allowed::Trust(keys.clone()))
                }
                Some(Step::Install(machine)) => {
                    texts = texts.child(line(tr!("computers.install"), theme.text_secondary));
                    (
                        tr!("computers.install_action"),
                        Allowed::Install(machine.clone()),
                    )
                }
                Some(Step::Replace(machine)) => {
                    texts = texts.child(line(tr!("computers.replace"), theme.warning));
                    (
                        tr!("computers.replace_action"),
                        Allowed::Replace(machine.clone()),
                    )
                }
                Some(Step::Failed(error)) => {
                    texts = texts.child(line(error.clone(), theme.danger));
                    (tr!("computers.try_again"), Allowed::Look)
                }
                Some(Step::Working(text)) => (text.clone(), Allowed::Look),
                None => (tr!("computers.open"), Allowed::Look),
            };
            let target = computer.clone();
            card = card.child(
                div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(theme.border)
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(texts)
                    .child(self.control_button(
                        format!("computer-open-{id}"),
                        action,
                        cx,
                        move |this, _, cx| this.open_computer(target.clone(), allowed.clone(), cx),
                    ))
                    .when(!working, |row| {
                        row.child(self.control_button(
                            format!("computer-remove-{id}"),
                            tr!("common.remove"),
                            cx,
                            move |this, _, cx| {
                                this.computers.steps.remove(&id);
                                this.change_computers(move || computers::remove(id), cx);
                            },
                        ))
                    }),
            );
        }
        if ui.adding {
            for (label, input, field) in [
                (tr!("computers.address"), &ui.address, "address"),
                (tr!("computers.name"), &ui.name, "name"),
                (tr!("computers.port"), &ui.port, "port"),
            ] {
                card = card.child(line(label, theme.text_secondary)).child(
                    TextField::new(
                        SharedString::from(format!("computer-{field}")),
                        input.clone(),
                    )
                    .w_full(),
                );
            }
            card = card
                .child(line(tr!("computers.key_hint"), theme.text_tertiary))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(self.control_button(
                            "computer-save",
                            tr!("computers.save"),
                            cx,
                            |this, _, cx| this.save_computer(cx),
                        ))
                        .child(self.control_button(
                            "computer-cancel",
                            tr!("common.cancel"),
                            cx,
                            |this, _, cx| {
                                this.computers.adding = false;
                                this.computers.error = None;
                                cx.notify();
                            },
                        )),
                );
        } else if ui.loaded {
            card = card.child(div().flex().child(self.control_button(
                "computer-add",
                tr!("computers.add"),
                cx,
                |this, window, cx| {
                    let ui = &mut this.computers;
                    ui.adding = true;
                    ui.error = None;
                    for input in [&ui.name, &ui.address, &ui.port] {
                        input.update(cx, |input, cx| input.clear(cx));
                    }
                    let focus = ui.address.read(cx).focus();
                    window.focus(&focus, cx);
                    cx.notify();
                },
            )));
        }
        if let Some(error) = &ui.error {
            card = card.child(line(error.clone(), theme.danger));
        }
        card.into_any_element()
    }
}
/// `Linux · x86_64 · 8 cores · 16 GB`, leaving out what is not known.
fn describe(machine: &Machine) -> String {
    let mut parts = vec![machine.system.clone(), machine.machine.clone()];
    if let Some(cores) = machine.cores {
        parts.push(tr!("computers.cores", count = cores));
    }
    if let Some(memory) = machine.memory_mb {
        parts.push(format!("{} GB", memory.div_ceil(1024)));
    }
    parts.retain(|part| !part.is_empty());
    parts.join(" · ")
}

/// `Agents: Claude Code (me@work.example), Codex (Signed out), Grok`.
fn describe_agents(probes: &[ProviderProbe], accounts: &[HarnessAccountStatus]) -> String {
    let agents: Vec<_> = probes
        .iter()
        .filter(|probe| probe.installed)
        .map(|probe| {
            let name = probe.provider.display_name();
            let accounts: Vec<_> = accounts
                .iter()
                .filter(|account| account.provider == probe.provider)
                .map(super::accounts::account_choice)
                .collect();
            match accounts.is_empty() {
                true => name.to_owned(),
                false => format!("{name} ({})", accounts.join(", ")),
            }
        })
        .collect();
    if agents.is_empty() {
        return tr!("computers.no_agents");
    }
    tr!("computers.agents", list = agents.join(", "))
}
fn project_origin(
    daemon: &waku_client::DaemonClient,
    project_id: Uuid,
) -> anyhow::Result<Option<waku_client::ProjectOrigin>> {
    match daemon.request(
        Uuid::nil(),
        Uuid::nil(),
        waku_client::Command::ReadProjectOrigin { project_id },
    )? {
        waku_client::ResponsePayload::ProjectOrigin { origin } => Ok(origin),
        _ => anyhow::bail!(tr!("computers.project_failed")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_shows_its_agents_with_their_sign_ins() {
        let probe = |provider, installed| ProviderProbe {
            provider,
            installed,
            path: None,
            models: Vec::new(),
            agent_presets: Vec::new(),
        };
        let account = |email: Option<&str>| HarnessAccountStatus {
            id: Some(Uuid::new_v4()),
            provider: ProviderKind::Claude,
            name: "Work".into(),
            directory: PathBuf::new(),
            email: email.map(str::to_owned),
            signed_in: email.is_some(),
            signing_in: false,
            sign_in_error: None,
        };
        let text = describe_agents(
            &[
                probe(ProviderKind::Claude, true),
                probe(ProviderKind::Codex, false),
                probe(ProviderKind::Grok, true),
            ],
            &[account(Some("me@work.example")), account(None)],
        );
        assert!(text.contains("Work · me@work.example"), "{text}");
        assert!(text.contains(&tr!("accounts.signed_out")), "{text}");
        assert!(text.contains(ProviderKind::Grok.display_name()), "{text}");
        assert!(!text.contains(ProviderKind::Codex.display_name()), "{text}");
        assert_eq!(describe_agents(&[], &[]), tr!("computers.no_agents"));
    }

    #[test]
    fn a_download_is_compared_with_its_published_hash() {
        assert_eq!(
            sha256_hex(b"ion"),
            // `printf ion | sha256sum`
            "d6806158f75334002321a9333b6b02b9b84b51433400afb68bb197bddc2db6a5"
        );
    }
}
