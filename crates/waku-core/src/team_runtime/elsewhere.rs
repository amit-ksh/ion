//! Giving an agent's work to one of the user's other computers. To the rest of
//! Ion it looks like any harness: words arrive as they are written, questions
//! can be answered, and when the turn ends the changed files are here.
//!
//! The other computer keeps going when this one sleeps or restarts. What is
//! needed to collect the result is written down as soon as the work starts.
use std::io::Write as _;
use std::sync::OnceLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use crossbeam_channel::select;
use waku_client::computers::{self, Found, Link};
use waku_client::{DaemonRejection, DaemonSupervisor};
use waku_protocol::board::BoardTask;
use waku_protocol::errand::*;
use waku_protocol::{Command, ResponsePayload};

use super::board::BoardJob;
use super::*;
use crate::errand_files as files;

/// How long the other computer may be silent before Ion asks how it is going.
const SILENCE: Duration = Duration::from_secs(5);
/// How often to try a computer that dropped out while files travel, once a
/// second. Counted, because a clock also runs while this computer sleeps.
const TRIES: usize = 600;

/// An open way to another computer. Dropping it closes the way, not the work.
pub(crate) struct Reached {
    name: String,
    supervisor: DaemonSupervisor,
    _link: Option<Arc<Link>>,
}
type Open = dyn Fn(Uuid) -> Result<Reached> + Send + Sync;

pub(crate) struct Elsewhere {
    open: Box<Open>,
    ways: Mutex<HashMap<Uuid, Weak<Reached>>>,
    /// Set when this computer stops: the work there must not be stopped too.
    leaving: AtomicBool,
}

/// What it takes to collect the result after a restart.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub(crate) struct Away {
    computer: Uuid,
    /// The files it started from, and where they go back.
    commit: String,
    folder: PathBuf,
}

/// One piece of work about to leave.
pub(super) struct Leaving<'a> {
    pub computer: Uuid,
    pub errand: Errand,
    pub folder: &'a Path,
    /// Changes are not wanted back.
    pub reading: bool,
}

/// Connect to a computer from the user's list, as the desktop left it.
fn open_saved(id: Uuid) -> Result<Reached> {
    let computer = computers::load()?
        .into_iter()
        .find(|computer| computer.id == id)
        .context("The computer this agent works on was removed. Choose another one for it")?;
    let ours = format!("-p{}", waku_protocol::PROTOCOL_VERSION);
    let prepare = || {
        format!(
            "Open {} once in Ion, so that it can work for you",
            computer.name
        )
    };
    let build = computer
        .ready
        .clone()
        .filter(|build| build.ends_with(&ours))
        .with_context(prepare)?;
    let machine = match computers::inspect(&computer, &build)? {
        Found::Ready(machine) => machine,
        Found::UnknownHost(_) => bail!(prepare()),
    };
    let (supervisor, link) = computers::connect(&computer, &machine, &build).map_err(|error| {
        if error.is::<computers::NotStarted>() {
            anyhow::anyhow!(prepare())
        } else {
            error
        }
    })?;
    Ok(Reached {
        name: computer.name,
        supervisor,
        _link: Some(link),
    })
}

impl Reached {
    fn ask(&self, request: ErrandRequest) -> Result<ErrandReply> {
        match self.supervisor.client().request(
            Uuid::nil(),
            Uuid::nil(),
            Command::Errand { request },
        )? {
            ResponsePayload::Errand { reply } => Ok(reply),
            _ => bail!("{} gave an unexpected answer", self.name),
        }
    }
    /// The same, through a connection that comes and goes. A refusal is final.
    fn insist(&self, request: ErrandRequest, given_up: &dyn Fn() -> bool) -> Result<ErrandReply> {
        let mut tries = 0;
        loop {
            match self.ask(request.clone()) {
                Err(error) if !error.is::<DaemonRejection>() => {
                    tries += 1;
                    ensure!(
                        !given_up() && tries < TRIES,
                        "{} cannot be reached",
                        self.name
                    );
                    thread::sleep(Duration::from_secs(1));
                }
                answer => return answer,
            }
        }
    }
    fn look(&self, id: Uuid) -> Result<ErrandState> {
        match self.ask(ErrandRequest::Look { id })? {
            ErrandReply::State { state } => Ok(state),
            _ => bail!("{} gave an unexpected answer", self.name),
        }
    }

    /// Send what the other computer does not have yet.
    fn send_files(
        &self,
        errand: &Errand,
        folder: &Path,
        known: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<()> {
        if known == Some(errand.commit.as_str()) {
            return Ok(());
        }
        let file = Temporary::new("bundle");
        let size = files::pack(folder, errand.id, &errand.commit, known, &file.0)?;
        ensure!(size <= MAX_FILES, "This project is larger than 1 GB");
        let mut source = std::fs::File::open(&file.0)?;
        let mut offset = 0;
        while offset < size {
            ensure!(!cancelled.load(Ordering::Acquire), "The agent was stopped");
            let mut part = Vec::with_capacity(PART.min((size - offset) as usize));
            std::io::Read::read_to_end(
                &mut std::io::Read::take(&mut source, PART as u64),
                &mut part,
            )?;
            self.ask(ErrandRequest::Receive {
                id: errand.id,
                offset,
                data: BASE64.encode(&part),
            })?;
            offset += part.len() as u64;
        }
        Ok(())
    }

    /// Fetch what the agent changed and put it where the task's files are.
    fn bring_back(
        &self,
        id: Uuid,
        away: &Away,
        reading: bool,
        given_up: &dyn Fn() -> bool,
    ) -> Result<()> {
        // Its last word comes a moment before it is done.
        while matches!(
            self.insist(ErrandRequest::Look { id }, given_up)?,
            ErrandReply::State {
                state: ErrandState::Working
            }
        ) {
            ensure!(!given_up(), "The agent was stopped");
            thread::sleep(Duration::from_millis(200));
        }
        if !reading {
            let ErrandReply::Packed { commit, size } =
                self.insist(ErrandRequest::Pack { id }, given_up)?
            else {
                bail!("{} gave an unexpected answer", self.name);
            };
            ensure!(size <= MAX_FILES, "The result is larger than 1 GB");
            if let Some(commit) = &commit {
                let file = Temporary::new("result");
                let mut target = std::fs::File::create(&file.0)?;
                let mut offset = 0;
                while offset < size {
                    let ErrandReply::Part { data } =
                        self.insist(ErrandRequest::Take { id, offset }, given_up)?
                    else {
                        bail!("{} gave an unexpected answer", self.name);
                    };
                    let part = BASE64.decode(data).context("The files arrived damaged")?;
                    ensure!(!part.is_empty(), "The files arrived damaged");
                    target.write_all(&part)?;
                    offset += part.len() as u64;
                }
                drop(target);
                files::unpack(&away.folder, id, commit, &file.0)?;
                files::apply(&away.folder, &away.commit, commit)?;
            }
            let latest = commit.as_deref().unwrap_or(&away.commit);
            files::remember(&away.folder, away.computer, id, latest);
        }
        files::release(&away.folder, id);
        // Its copy goes by itself later if this does not arrive.
        let _ = self.ask(ErrandRequest::Forget { id });
        Ok(())
    }
}

/// A file of this process, gone when it is no longer needed.
struct Temporary(PathBuf);
impl Temporary {
    fn new(kind: &str) -> Self {
        Self(std::env::temp_dir().join(format!("ion-{}.{kind}", Uuid::new_v4())))
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Elsewhere {
    pub(super) fn new() -> Self {
        Self::with(Box::new(open_saved))
    }
    pub(super) fn with(open: Box<Open>) -> Self {
        Self {
            open,
            ways: Mutex::default(),
            leaving: AtomicBool::new(false),
        }
    }
    pub(super) fn leave(&self) {
        self.leaving.store(true, Ordering::Release);
    }
    fn is_leaving(&self) -> bool {
        self.leaving.load(Ordering::Acquire)
    }
    fn reach(&self, computer: Uuid) -> Result<Arc<Reached>> {
        if let Some(way) = self.ways.lock().get(&computer).and_then(Weak::upgrade) {
            return Ok(way);
        }
        // Not while others wait for the list: a computer that is off takes long.
        let way = Arc::new((self.open)(computer)?);
        self.ways.lock().insert(computer, Arc::downgrade(&way));
        Ok(way)
    }

    /// Send the files, start the agent there and follow it.
    pub(super) fn start(
        self: &Arc<Self>,
        leaving: Leaving<'_>,
        cancelled: &AtomicBool,
        events: DriverEventSender,
    ) -> Result<(driver::DriverHandle, Away)> {
        let Leaving {
            computer,
            mut errand,
            folder,
            reading,
        } = leaving;
        ensure!(
            crate::checkpoint::is_git_repository(folder),
            "Only a project with version history can be worked on by another computer"
        );
        let there = self.reach(computer)?;
        let ErrandReply::Known { commit: known } = there.ask(ErrandRequest::Known {
            project_id: errand.project_id,
        })?
        else {
            bail!("{} gave an unexpected answer", there.name);
        };
        errand.commit = files::snapshot(folder, known.as_deref())?;
        errand.folder = files::place_in_repository(folder)?;
        let away = Away {
            computer,
            commit: errand.commit.clone(),
            folder: folder.to_owned(),
        };
        // Kept here as well, or Git may drop it before the result comes back.
        files::hold(folder, errand.id, &errand.commit)?;
        there.send_files(&errand, folder, known.as_deref(), cancelled)?;
        let (id, runtime_id) = (errand.id, errand.runtime_id);
        // Listen first, so that not a word is missed.
        let client = there.supervisor.client();
        let words = client.subscribe(id, runtime_id);
        there
            .ask(ErrandRequest::Start {
                errand: Box::new(errand),
            })
            .map_err(|error| anyhow::anyhow!("{}: {error:#}", there.name))?;
        let (open, closed) = bounded(1);
        let follower = Follower {
            elsewhere: self.clone(),
            there: there.clone(),
            id,
            runtime_id,
            away: away.clone(),
            reading,
            events: events.clone(),
            closed,
        };
        thread::Builder::new()
            .name(format!("ion-away-{id}"))
            .spawn(move || follower.follow(client, words))?;
        let handle = driver::DriverHandle::from_control(Arc::new(Control {
            elsewhere: self.clone(),
            there,
            id,
            runtime_id,
            prompted: AtomicBool::new(false),
            events,
            _open: open,
        }));
        Ok((handle, away))
    }
}

/// Passes on what the agent says until it is done.
struct Follower {
    elsewhere: Arc<Elsewhere>,
    there: Arc<Reached>,
    id: Uuid,
    runtime_id: Uuid,
    away: Away,
    reading: bool,
    events: DriverEventSender,
    /// Closes when nobody here waits for the work anymore.
    closed: Receiver<()>,
}
impl Follower {
    fn follow(
        self,
        mut client: waku_client::DaemonClient,
        mut words: Receiver<waku_protocol::SequencedEvent>,
    ) {
        let connections = self.there.supervisor.subscribe_clients();
        loop {
            select! {
                recv(self.closed) -> _ => break,
                recv(words) -> word => match word {
                    Ok(word) => {
                        let event = match waku_protocol::event_from_wire(word.event) {
                            Ok(event) => event,
                            Err(error) => DriverEvent::Error(format!("{error:#}")),
                        };
                        match event {
                            // Its session can only be continued over there.
                            DriverEvent::Connected { .. } => {
                                let _ = self.events.send(DriverEvent::Connected { provider_cursor: None });
                            }
                            DriverEvent::TurnFinished { .. } | DriverEvent::ProcessExited => {
                                self.finish(event);
                                break;
                            }
                            event => if self.events.send(event).is_err() { break },
                        }
                    }
                    // The connection is gone, the work is not. Wait for the next one.
                    Err(_) => {
                        let next = loop {
                            select! {
                                recv(self.closed) -> _ => return,
                                recv(connections) -> next => match next {
                                    Ok(next) if next.same_connection(&client) => {}
                                    Ok(next) => break next,
                                    Err(_) => return,
                                }
                            }
                        };
                        client = next;
                        words = client.subscribe(self.id, self.runtime_id);
                    }
                },
                default(SILENCE) => match self.there.look(self.id) {
                    Ok(ErrandState::Working) | Err(_) => {}
                    // It ended and its last words were lost on the way.
                    Ok(ErrandState::Done { answer }) => {
                        let _ = self.events.send(DriverEvent::TextDelta(answer));
                        self.finish(DriverEvent::TurnFinished { success: true, summary: None });
                        break;
                    }
                    Ok(ErrandState::Failed { reason }) => {
                        self.finish(DriverEvent::TurnFinished { success: false, summary: Some(reason) });
                        break;
                    }
                    Ok(ErrandState::Unknown) => {
                        let _ = self.events.send(DriverEvent::TurnFinished {
                            success: false,
                            summary: Some(format!("{} restarted while the agent was working", self.there.name)),
                        });
                        break;
                    }
                },
            }
        }
        client.unsubscribe(self.id, self.runtime_id);
    }

    /// The turn counts as finished once its files are here.
    fn finish(&self, event: DriverEvent) {
        let given_up = || {
            self.elsewhere.is_leaving()
                || matches!(
                    self.closed.try_recv(),
                    Err(crossbeam_channel::TryRecvError::Disconnected)
                )
        };
        let event = match self
            .there
            .bring_back(self.id, &self.away, self.reading, &given_up)
        {
            Ok(()) => event,
            Err(_) if self.elsewhere.is_leaving() => return,
            Err(error) => DriverEvent::TurnFinished {
                success: false,
                summary: Some(format!("{error:#}")),
            },
        };
        let _ = self.events.send(event);
    }
}

/// Answers and stop requests on their way to the agent.
struct Control {
    elsewhere: Arc<Elsewhere>,
    there: Arc<Reached>,
    id: Uuid,
    runtime_id: Uuid,
    /// The first message left together with the files.
    prompted: AtomicBool,
    events: DriverEventSender,
    _open: Sender<()>,
}
impl Control {
    fn pass_on(&self, command: Command) {
        let client = self.there.supervisor.client();
        if let Err(error) = client.notify(self.id, self.runtime_id, command) {
            let _ = self.events.send(DriverEvent::Error(format!(
                "{} cannot be reached: {error:#}",
                self.there.name
            )));
        }
    }
}
impl driver::DriverControl for Control {
    fn prompt(&self, prompt: String) {
        if self.prompted.swap(true, Ordering::AcqRel) {
            self.pass_on(Command::Steer { prompt });
        }
    }
    fn cancel(&self) {
        if self.elsewhere.is_leaving() {
            // This computer stops, the agent does not.
            let _ = self.events.send(DriverEvent::ProcessExited);
            return;
        }
        let (there, id) = (self.there.clone(), self.id);
        thread::spawn(move || {
            if let Err(error) = there.ask(ErrandRequest::Stop { id }) {
                eprintln!("Stop on {}: {error:#}", there.name);
            }
        });
    }
    fn respond(&self, request_id: String, option_id: String) {
        self.pass_on(Command::Respond {
            request_id,
            option_id,
        });
    }
    fn respond_user_input(&self, request_id: String, answers: Vec<UserInputAnswer>) {
        self.pass_on(Command::RespondUserInput {
            request_id,
            answers,
        });
    }
    fn rollback(&self, _turns: usize) -> Result<Option<ProviderResumeCursor>> {
        bail!("Work on another computer cannot be rewound")
    }
}

impl TeamRuntime {
    /// Collect what other computers did for the board while this one was away.
    pub(super) fn pick_up_errands(self: &Arc<Self>) -> Result<()> {
        for (task, claim, away) in self.control.errands_to_pick_up()? {
            let cancelled = Arc::new(AtomicBool::new(false));
            let (runtime, cancel, id) = (self.clone(), cancelled.clone(), task.id);
            let thread = thread::Builder::new()
                .name(format!("ion-collect-{id}"))
                .spawn(move || {
                    let result = runtime.pick_up(&task, &away, &cancel);
                    if !runtime.stopping.load(Ordering::Acquire)
                        && let Some(thread) = task.thread
                    {
                        runtime.control.forget_errand(thread);
                    }
                    runtime.settle_board_task(id, claim, result);
                })?;
            self.board_jobs
                .lock()
                .insert(id, BoardJob::reading(cancelled, thread));
        }
        Ok(())
    }

    fn pick_up(&self, task: &BoardTask, away: &Away, cancelled: &AtomicBool) -> Result<String> {
        let id = task.thread.context("This task has no conversation")?;
        let given_up =
            || cancelled.load(Ordering::Acquire) || self.stopping.load(Ordering::Acquire);
        let pause = |seconds: u64| {
            for _ in 0..seconds * 4 {
                if !given_up() {
                    thread::sleep(Duration::from_millis(250));
                }
            }
        };
        let mut wait = 2;
        let there = loop {
            ensure!(!given_up(), "The agent was stopped");
            match self.elsewhere.reach(away.computer) {
                Ok(there) => break there,
                Err(error) => {
                    static SAID: OnceLock<()> = OnceLock::new();
                    SAID.get_or_init(|| eprintln!("Collecting work: {error:#}"));
                    pause(wait);
                    wait = (wait * 2).min(60);
                }
            }
        };
        let mut stopped = false;
        let state = loop {
            if self.stopping.load(Ordering::Acquire) {
                bail!("Ion is closing");
            }
            if cancelled.load(Ordering::Acquire) && !stopped {
                stopped = there.ask(ErrandRequest::Stop { id }).is_ok();
                ensure!(stopped, "{} cannot be reached", there.name);
            }
            match there.look(id) {
                Ok(ErrandState::Working) => thread::sleep(Duration::from_secs(1)),
                Ok(state) => break state,
                Err(_) => pause(2),
            }
        };
        if state == ErrandState::Unknown {
            bail!("{} restarted while the agent was working", there.name);
        }
        self.adopt_conversation(id, &there)?;
        there.bring_back(id, away, false, &|| self.stopping.load(Ordering::Acquire))?;
        match state {
            ErrandState::Done { answer } => Ok(answer),
            ErrandState::Failed { reason } => bail!(reason),
            ErrandState::Working | ErrandState::Unknown => unreachable!("handled above"),
        }
    }

    /// The conversation as the other computer has it, which is all of it.
    fn adopt_conversation(&self, id: Uuid, there: &Reached) -> Result<()> {
        let ResponsePayload::Session {
            session: Some(theirs),
        } = there.supervisor.client().request(
            Uuid::nil(),
            Uuid::nil(),
            Command::HydrateSession { session_id: id },
        )?
        else {
            return Ok(());
        };
        let mut state = self.state.lock();
        let ours = state
            .session_mut(id)
            .context("The conversation was removed")?;
        // After a restart only its outline is loaded; its folder comes with the rest.
        self.store.hydrate(ours)?;
        let mut adopted = theirs;
        adopted.project_id = ours.project_id;
        adopted.title = ours.title.clone();
        adopted.workspace = ours.workspace.clone();
        adopted.account_id = ours.account_id;
        adopted.model = ours.model.clone();
        adopted.created_at = ours.created_at;
        // Both belong to a process over there.
        adopted.provider_cursor = None;
        adopted.runtime_event_cursor = None;
        *ours = adopted;
        self.store.save(&mut state)?;
        drop(state);
        self.publisher().tasks_changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
