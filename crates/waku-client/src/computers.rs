//! Other computers, reached with the user's own `ssh`. Ion keeps no password
//! or key: whatever already lets `ssh name` in is what connects here. The
//! daemon there listens on that computer only, and an SSH tunnel leads to it.
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail, ensure};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::DaemonSupervisor;

mod windows;

const QUICK: Duration = Duration::from_secs(45);
const UPLOAD: Duration = Duration::from_secs(15 * 60);
const MAX_COMPUTERS: usize = 32;
/// Set in tests, so no test ever reaches a real computer.
const SSH_PROGRAM_ENV: &str = "ION_SSH_PROGRAM";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
    pub id: Uuid,
    pub name: String,
    /// `user@host`, or a name from the user's own SSH configuration.
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The build that was opened there last. Work can be sent there without a
    /// window only once a person has set that computer up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<String>,
}
impl Computer {
    pub fn new(name: &str, address: &str, port: Option<u16>) -> anyhow::Result<Self> {
        let address = address.trim();
        // `ssh` reads a leading dash as an option, and options can run programs.
        ensure!(
            !address.is_empty()
                && address.len() <= 255
                && !address.starts_with('-')
                && !address.contains("@-")
                && address
                    .chars()
                    .all(|c| c.is_alphanumeric() || "@.-_:%[]\\+".contains(c)),
            "Enter an SSH address such as me@server.example"
        );
        ensure!(port != Some(0), "Enter a port between 1 and 65535");
        let name = name.trim();
        let name = if name.is_empty() { address } else { name };
        ensure!(name.chars().count() <= 80, "Use a shorter name");
        Ok(Self {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            address: address.to_owned(),
            port,
            ready: None,
        })
    }
}

/// The saved list. It holds addresses only, never a secret.
#[derive(Default, Deserialize, Serialize)]
struct SavedComputers {
    computers: Vec<Computer>,
}
fn folder() -> PathBuf {
    crate::persistence::StateStore::default_path()
        .parent()
        .map_or_else(std::env::temp_dir, Path::to_path_buf)
}
/// Window state of one computer, kept apart from this computer's own.
pub fn window_state_path(id: Uuid) -> PathBuf {
    folder().join("computers").join(format!("{id}.json"))
}
pub fn load() -> anyhow::Result<Vec<Computer>> {
    load_from(&folder().join("computers.json"))
}
fn load_from(path: &Path) -> anyhow::Result<Vec<Computer>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice::<SavedComputers>(&bytes)
            .context("The saved computers could not be read")?
            .computers),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error).context("The saved computers could not be read"),
    }
}
pub fn add(computer: Computer) -> anyhow::Result<Vec<Computer>> {
    change(&folder().join("computers.json"), |computers| {
        ensure!(computers.len() < MAX_COMPUTERS, "Remove a computer first");
        ensure!(
            !computers
                .iter()
                .any(|c| c.address == computer.address && c.port == computer.port),
            "This computer is already in the list"
        );
        computers.push(computer);
        Ok(())
    })
}
/// Forgets the address. The daemon and any work there stay as they are.
pub fn remove(id: Uuid) -> anyhow::Result<Vec<Computer>> {
    change(&folder().join("computers.json"), |computers| {
        computers.retain(|computer| computer.id != id);
        Ok(())
    })
}
/// A person opened this computer with `build`, so agents may work there too.
pub fn mark_ready(id: Uuid, build: &str) -> anyhow::Result<Vec<Computer>> {
    change(&folder().join("computers.json"), |computers| {
        if let Some(computer) = computers.iter_mut().find(|computer| computer.id == id) {
            computer.ready = Some(build.to_owned());
        }
        Ok(())
    })
}
fn change(
    path: &Path,
    edit: impl FnOnce(&mut Vec<Computer>) -> anyhow::Result<()>,
) -> anyhow::Result<Vec<Computer>> {
    let mut computers = load_from(path)?;
    edit(&mut computers)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = path.with_extension("json.part");
    std::fs::write(
        &part,
        serde_json::to_vec_pretty(&SavedComputers {
            computers: computers.clone(),
        })?,
    )?;
    std::fs::rename(&part, path)?;
    Ok(computers)
}

/// Names the daemon an app of this version can talk to.
pub fn build(app_version: &str) -> String {
    format!("{app_version}-p{}", waku_protocol::PROTOCOL_VERSION)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Found {
    /// Never connected before. The user compares the fingerprints first.
    UnknownHost(HostKeys),
    /// Reached, with everything needed to decide what comes next.
    Ready(Machine),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostKeys {
    pub fingerprints: Vec<String>,
    lines: String,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Machine {
    /// `Linux`, `Darwin` or `Windows`.
    pub system: String,
    pub machine: String,
    pub cores: Option<u32>,
    pub memory_mb: Option<u64>,
    pub installed: bool,
    /// Which build runs there now; it may belong to another Ion version.
    pub running: Option<String>,
}
impl Machine {
    /// The name of the matching published daemon, when there is one.
    pub fn target(&self) -> Option<&'static str> {
        match (self.system.as_str(), self.machine.as_str()) {
            ("Linux", "x86_64" | "amd64") => Some("x86_64-unknown-linux-gnu"),
            ("Linux", "aarch64" | "arm64") => Some("aarch64-unknown-linux-gnu"),
            ("Darwin", "arm64") => Some("aarch64-apple-darwin"),
            ("Darwin", "x86_64") => Some("x86_64-apple-darwin"),
            // Windows on Arm runs it too.
            ("Windows", _) => Some("x86_64-pc-windows-msvc"),
            _ => None,
        }
    }
    fn is_windows(&self) -> bool {
        self.system == "Windows"
    }
}

/// Shared by every script: where Ion's files are, and whether its daemon runs.
/// Answers carry a mark, because a login file may print text of its own.
const PRELUDE: &str = r#"umask 077
ion="$HOME/.local/share/ion-remote"; run="$ion/run"
say() { printf 'ION %s=%s\n' "$1" "$2"; }
command_of() {
  if [ -r "/proc/$1/cmdline" ]; then tr '\0' ' ' < "/proc/$1/cmdline"; else ps -p "$1" -o command= 2>/dev/null; fi
}
running() {
  [ -s "$run/pid" ] || return 1
  pid=$(cat "$run/pid"); kill -0 "$pid" 2>/dev/null || return 1
  command_of "$pid" | grep -q waku-daemon
}
"#;
const INSPECT: &str = r#"say system "$(uname -s)"; say machine "$(uname -m)"
say cores "$(getconf _NPROCESSORS_ONLN 2>/dev/null)"
if [ -r /proc/meminfo ]; then say memory "$(awk '/^MemTotal/{print int($2/1024)}' /proc/meminfo)"
else say memory "$(( $(sysctl -n hw.memsize 2>/dev/null || echo 0) / 1048576 ))"; fi
[ -x "$ion/bin/$build/waku-daemon" ] && say installed yes
running && say running "$(cat "$run/build" 2>/dev/null)"
say done yes
"#;
/// Starts the daemon unless the right one already runs. It belongs to no
/// terminal, so it goes on when this connection ends.
const START: &str = r#"mkdir -p "$run"
tries=0
while ! mkdir "$run/lock" 2>/dev/null; do
  tries=$((tries+1)); [ $tries -gt 40 ] && rmdir "$run/lock" 2>/dev/null; sleep 0.5
done
trap 'rmdir "$run/lock" 2>/dev/null' EXIT
if running; then
  now=$(cat "$run/build" 2>/dev/null)
  if [ "$now" != "$build" ]; then say other "$now"; exit 0; fi
else
  bin="$ion/bin/$build/waku-daemon"
  [ -x "$bin" ] || { say missing yes; exit 0; }
  [ -s "$run/token" ] || head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > "$run/token"
  : > "$run/ready.json"; cd "$HOME" || exit 1
  WAKU_DAEMON_TOKEN_FILE="$run/token" nohup $(command -v setsid) "$bin" --bind 127.0.0.1:0 </dev/null >"$run/ready.json" 2>"$run/daemon.log" &
  echo $! > "$run/pid"; printf %s "$build" > "$run/build"
  tries=0
  while [ ! -s "$run/ready.json" ] && [ $tries -lt 100 ] && running; do tries=$((tries+1)); sleep 0.2; done
fi
if [ -s "$run/ready.json" ]; then say ready "$(head -n 1 "$run/ready.json")"; say token "$(cat "$run/token")"
else say failed "$(tail -n 3 "$run/daemon.log" 2>/dev/null | tr '\n' ' ')"; fi
"#;
const STOP: &str = r#"if running; then
  kill "$pid"; tries=0
  while kill -0 "$pid" 2>/dev/null && [ $tries -lt 100 ]; do tries=$((tries+1)); sleep 0.2; done
  kill -0 "$pid" 2>/dev/null && { say failed "It did not stop"; exit 0; }
fi
rm -f "$run/pid"; say done yes
"#;

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}
fn script(build: &str, body: &str) -> String {
    format!("build={}\n{PRELUDE}{body}", quoted(build))
}
/// The marked answers of a script, last one winning.
fn answer<'a>(output: &'a str, name: &str) -> Option<&'a str> {
    output
        .lines()
        .rev()
        .find_map(|line| {
            line.trim_end()
                .strip_prefix("ION ")?
                .strip_prefix(name)?
                .strip_prefix('=')
        })
        .filter(|value| !value.is_empty())
}
fn known_hosts() -> PathBuf {
    folder().join("known_hosts")
}

/// A console program without a console window flashing up on Windows.
fn program(name: &str) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(name);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
fn ssh(computer: &Computer) -> Command {
    let mut command = match std::env::var_os(SSH_PROGRAM_ENV) {
        Some(stand_in) => Command::new(stand_in),
        None => program("ssh"),
    };
    command.args([
        "-T",
        // Never wait for a typed answer nobody can see.
        "-oBatchMode=yes",
        "-oStrictHostKeyChecking=yes",
        "-oConnectTimeout=15",
        "-oServerAliveInterval=15",
        "-oServerAliveCountMax=3",
        "-oForwardAgent=no",
        "-oForwardX11=no",
    ]);
    // Ion's own list comes first, then the user's, which stays untouched.
    command.arg(format!(
        "-oUserKnownHostsFile=\"{}\" ~/.ssh/known_hosts ~/.ssh/known_hosts2",
        known_hosts().to_string_lossy().replace('\\', "/")
    ));
    if let Some(port) = computer.port {
        command.arg("-p").arg(port.to_string());
    }
    command
}
struct Finished {
    ok: bool,
    /// `ssh` itself failed; any other failure comes from the other computer.
    unreached: bool,
    output: String,
    error: String,
}
/// Run a command to its end, giving up after `limit`.
fn finish(mut command: Command, input: Vec<u8>, limit: Duration) -> anyhow::Result<Finished> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("OpenSSH is not installed on this computer")?;
    let mut stdin = child.stdin.take().context("ssh has no input")?;
    std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(1024 * 1024).read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let output = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let error = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            bail!("The computer took too long to answer");
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    Ok(Finished {
        ok: status.success(),
        unreached: status.code() == Some(255),
        output: output.join().unwrap_or_default(),
        error: error.join().unwrap_or_default(),
    })
}
/// What `ssh` said, in words that say what to do.
fn explain(error: &str) -> String {
    let has = |text: &str| error.contains(text);
    if has("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        "This computer's identity changed since you last connected. Ion will not connect: either it was reinstalled, or something else is answering for it. If you expected this, remove its old key with ssh-keygen -R".into()
    } else if has("Permission denied") || has("Too many authentication failures") {
        "The computer refused the sign-in. Set up an SSH key for it, so that ssh connects without asking for a password".into()
    } else if has("Could not resolve hostname") {
        "No computer was found at this address".into()
    } else if has("Connection refused") || has("timed out") || has("No route to host") {
        "The computer does not answer. Check that it is on and accepts SSH".into()
    } else {
        let last = error.lines().rev().find(|line| !line.trim().is_empty());
        format!(
            "SSH could not connect: {}",
            last.unwrap_or("no reason given").trim()
        )
    }
}
fn is_unknown_host(error: &str) -> bool {
    !error.contains("IDENTIFICATION HAS CHANGED")
        && (error.contains("Host key verification failed") || error.contains("host key is known"))
}
fn run(
    computer: &Computer,
    line: &str,
    input: Vec<u8>,
    limit: Duration,
) -> anyhow::Result<Finished> {
    let mut command = ssh(computer);
    command
        .args(["-oClearAllForwardings=yes", "--"])
        .arg(&computer.address)
        .arg(line);
    finish(command, input, limit)
}
fn run_script(computer: &Computer, script: String) -> anyhow::Result<Finished> {
    run(computer, "sh -s", script.into_bytes(), QUICK)
}
fn run_windows(computer: &Computer, script: String) -> anyhow::Result<Finished> {
    run(
        computer,
        &windows::run_input(),
        script.into_bytes(),
        // PowerShell itself can take many seconds to start on a busy PC.
        QUICK * 2,
    )
}
fn answers(done: Finished) -> anyhow::Result<String> {
    // The scripts report their own failures in an answer.
    ensure!(
        done.ok || done.output.contains("ION "),
        "{}",
        explain(&done.error)
    );
    Ok(done.output)
}

/// Look at a computer without changing anything on it.
pub fn inspect(computer: &Computer, build: &str) -> anyhow::Result<Found> {
    let mut done = run_script(computer, script(build, INSPECT))?;
    if !done.ok && is_unknown_host(&done.error) {
        return host_keys(computer).map(Found::UnknownHost);
    }
    // A Windows PC has no `sh`, or one that came with Git.
    let unix = answer(&done.output, "system").is_some_and(|system| {
        !["MINGW", "MSYS", "CYGWIN"]
            .iter()
            .any(|name| system.starts_with(name))
    });
    if !unix && !done.unreached {
        done = run_windows(computer, windows::script(build, windows::INSPECT))?;
    }
    let output = done.output;
    ensure!(
        answer(&output, "done").is_some(),
        "{}",
        if done.unreached {
            explain(&done.error)
        } else {
            "Ion found no shell it can use there. It works with Linux, macOS and Windows".into()
        }
    );
    Ok(Found::Ready(Machine {
        system: answer(&output, "system").unwrap_or_default().to_owned(),
        machine: answer(&output, "machine").unwrap_or_default().to_owned(),
        cores: answer(&output, "cores").and_then(|v| v.parse().ok()),
        memory_mb: answer(&output, "memory")
            .and_then(|v| v.parse().ok())
            .filter(|mb| *mb > 0),
        installed: answer(&output, "installed").is_some(),
        running: answer(&output, "running").map(str::to_owned),
    }))
}
/// The keys the computer shows, for the user to compare and accept.
fn host_keys(computer: &Computer) -> anyhow::Result<HostKeys> {
    // The user's configuration may give the name another address or port.
    let mut resolve = ssh(computer);
    resolve.args(["-G", "--"]).arg(&computer.address);
    let resolved = finish(resolve, Vec::new(), QUICK)?.output;
    let setting = |name: &str| {
        resolved
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty() && !value.starts_with('-') && value != "none")
    };
    let manual = "Connect to it once with ssh in a terminal, check its key there, and try again";
    ensure!(
        setting("proxyjump").is_none() && setting("proxycommand").is_none(),
        "This computer is reached through another one. {manual}"
    );
    let host = setting("hostname").context("SSH does not know this address")?;
    let port = setting("port").unwrap_or_else(|| "22".into());
    let mut scan = program("ssh-keyscan");
    scan.args(["-T", "10", "-p", &port, "--"]).arg(&host);
    let lines: String = finish(scan, Vec::new(), QUICK)?
        .output
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| format!("{line}\n"))
        .collect();
    ensure!(
        !lines.is_empty(),
        "The computer did not show its key. {manual}"
    );
    let mut print = program("ssh-keygen");
    print.args(["-l", "-f", "-"]);
    let fingerprints: Vec<String> = finish(print, lines.clone().into_bytes(), QUICK)?
        .output
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let print = words.nth(1)?;
            let kind = line.rsplit('(').next()?.trim_end_matches(')');
            Some(format!("{kind} {print}"))
        })
        .collect();
    ensure!(
        !fingerprints.is_empty(),
        "The computer's key could not be read. {manual}"
    );
    Ok(HostKeys {
        fingerprints,
        lines,
    })
}
/// Remember exactly the keys the user was shown.
pub fn trust(keys: &HostKeys) -> anyhow::Result<()> {
    let path = known_hosts();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(keys.lines.as_bytes())?;
    Ok(())
}
/// Put the daemon there. `archive` is a `.tar.gz` holding `waku-daemon`.
pub fn install(
    computer: &Computer,
    machine: &Machine,
    build: &str,
    archive: Vec<u8>,
) -> anyhow::Result<()> {
    let line = if machine.is_windows() {
        windows::install(build)
    } else {
        let body = format!(
            r#"build={}; umask 077; to="$HOME/.local/share/ion-remote/bin/$build"; part="$to.part.$$"
mkdir -p "$part" && tar -xzf - -C "$part" && chmod 700 "$part/waku-daemon" && rm -rf "$to" && mv "$part" "$to" && echo "ION done=yes"
rm -rf "$part""#,
            quoted(build)
        );
        format!("sh -c {}", quoted(&body))
    };
    let done = run(computer, &line, archive, UPLOAD)?;
    ensure!(
        answer(&done.output, "done").is_some(),
        "Ion could not be copied there: {}",
        answer(&done.output, "failed")
            .or(done.error.lines().last())
            .unwrap_or("no reason given")
            .trim()
    );
    Ok(())
}
/// Stop the daemon there. Work in progress ends, so ask the user first.
pub fn stop(computer: &Computer, machine: &Machine) -> anyhow::Result<()> {
    let output = answers(if machine.is_windows() {
        run_windows(computer, windows::script("", windows::STOP))?
    } else {
        run_script(computer, script("", STOP))?
    })?;
    ensure!(
        answer(&output, "done").is_some(),
        "The daemon there did not stop"
    );
    Ok(())
}

/// Why a daemon could not be used; each has its own next step.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NotStarted {
    NotInstalled,
    /// Another Ion version is running there, maybe with work in progress.
    OtherBuild(String),
}
impl std::fmt::Display for NotStarted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::NotInstalled => "Ion is not installed on this computer yet",
            Self::OtherBuild(_) => "Another version of Ion is running on this computer",
        })
    }
}
impl std::error::Error for NotStarted {}
struct Running {
    port: u16,
    token: String,
}
fn start(computer: &Computer, windows: bool, build: &str) -> anyhow::Result<Running> {
    let output = answers(if windows {
        run_windows(computer, windows::script(build, windows::START))?
    } else {
        run_script(computer, script(build, START))?
    })?;
    if let Some(other) = answer(&output, "other") {
        bail!(NotStarted::OtherBuild(other.to_owned()));
    }
    if answer(&output, "missing").is_some() {
        bail!(NotStarted::NotInstalled);
    }
    let Some(ready) = answer(&output, "ready") else {
        bail!(
            "Ion did not start there: {}",
            answer(&output, "failed")
                .unwrap_or("it gave no reason")
                .trim()
        );
    };
    let ready: waku_protocol::DaemonReady =
        serde_json::from_str(ready).context("Ion there gave an unreadable answer")?;
    let port = ready
        .address
        .parse::<std::net::SocketAddr>()
        .context("Ion there gave an unreadable address")?
        .port();
    let token = answer(&output, "token")
        .context("Ion there gave no key for this connection")?
        .to_owned();
    Ok(Running { port, token })
}

struct Tunnel(Child);
impl Tunnel {
    fn open(computer: &Computer, windows: bool, local: u16, remote: u16) -> anyhow::Result<Self> {
        let mut command = ssh(computer);
        command
            .args(["-oExitOnForwardFailure=yes", "-L"])
            .arg(format!("127.0.0.1:{local}:127.0.0.1:{remote}"))
            .arg("--")
            .arg(&computer.address)
            // It waits for input that never comes. If this app ends, however
            // suddenly, the input closes and the tunnel ends with it.
            .arg(if windows { windows::WAIT } else { "cat" })
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut tunnel = Self(command.spawn().context("OpenSSH could not be started")?);
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(25) {
            ensure!(!tunnel.ended(), "The SSH tunnel closed at once");
            if TcpStream::connect_timeout(
                &(Ipv4Addr::LOCALHOST, local).into(),
                Duration::from_millis(500),
            )
            .is_ok()
            {
                // The answer must come from this tunnel, not from a program
                // that took the port first.
                ensure!(!tunnel.ended(), "Another program uses the tunnel's port");
                return Ok(tunnel);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        bail!("The SSH tunnel did not open")
    }
    fn ended(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }
}
impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Keeps the way to one computer open. Dropping it closes the tunnel only;
/// the daemon there, and its work, go on.
pub struct Link {
    open: AtomicBool,
    /// Why the computer cannot be reached now. Its work is unknown, not failed.
    trouble: Mutex<Option<String>>,
    #[cfg(test)]
    cut: AtomicBool,
}
impl Link {
    pub fn trouble(&self) -> Option<String> {
        self.trouble.lock().clone()
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
    }
}
/// Start the daemon there if needed and connect to it. Blocking.
pub fn connect(
    computer: &Computer,
    machine: &Machine,
    build: &str,
) -> anyhow::Result<(DaemonSupervisor, Arc<Link>)> {
    let windows = machine.is_windows();
    let running = start(computer, windows, build)?;
    let local = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    let tunnel = Tunnel::open(computer, windows, local, running.port)?;
    let supervisor =
        DaemonSupervisor::connect(&format!("127.0.0.1:{local}"), running.token.clone())?;
    let link = Arc::new(Link {
        open: AtomicBool::new(true),
        trouble: Mutex::new(None),
        #[cfg(test)]
        cut: AtomicBool::new(false),
    });
    let (weak, computer, build) = (Arc::downgrade(&link), computer.clone(), build.to_owned());
    std::thread::Builder::new()
        .name("ion-computer-link".into())
        .spawn(move || {
            let mut tunnel = Some(tunnel);
            let mut wait = Duration::from_secs(1);
            loop {
                std::thread::sleep(wait);
                let Some(link) = weak.upgrade() else { return };
                if !link.open.load(Ordering::Acquire) {
                    return;
                }
                #[cfg(test)]
                if link.cut.swap(false, Ordering::AcqRel) {
                    tunnel = None;
                }
                if tunnel.as_mut().is_some_and(|tunnel| !tunnel.ended()) {
                    wait = Duration::from_secs(1);
                    continue;
                }
                tunnel = None;
                // Same local port and key, so the supervisor finds its way
                // back by itself and asks only for the events it missed.
                let again = start(&computer, windows, &build).and_then(|now| {
                    ensure!(
                        now.token == running.token,
                        "Ion there was set up again. Open this computer once more"
                    );
                    Tunnel::open(&computer, windows, local, now.port)
                });
                match again {
                    Ok(opened) => {
                        tunnel = Some(opened);
                        *link.trouble.lock() = None;
                        wait = Duration::from_secs(1);
                    }
                    Err(error) => {
                        *link.trouble.lock() = Some(error.to_string());
                        wait = (wait * 2).clamp(Duration::from_secs(2), Duration::from_secs(30));
                    }
                }
            }
        })
        .context("The connection could not be kept open")?;
    Ok((supervisor, link))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_cannot_become_an_ssh_option() {
        for address in [
            "me@server.example",
            "build-box",
            "me@10.0.0.4",
            "me@[fe80::1%eth0]",
        ] {
            assert!(Computer::new("", address, None).is_ok(), "{address}");
        }
        for address in [
            "",
            "-oProxyCommand=calc",
            "me@-oProxyCommand=calc",
            "host name",
            "host;reboot",
            "$(reboot)",
            "host\n-v",
        ] {
            assert!(Computer::new("", address, None).is_err(), "{address}");
        }
        assert!(Computer::new("", "host", Some(0)).is_err());
        assert_eq!(Computer::new(" ", "me@host", None).unwrap().name, "me@host");
    }

    #[test]
    fn the_list_is_saved_without_duplicates() {
        let folder = std::env::temp_dir().join(format!("ion-computers-{}", Uuid::new_v4()));
        let path = folder.join("computers.json");
        assert!(load_from(&path).unwrap().is_empty());
        let computer = Computer::new("Server", "me@host", Some(2222)).unwrap();
        change(&path, |list| {
            list.push(computer.clone());
            Ok(())
        })
        .unwrap();
        assert_eq!(load_from(&path).unwrap(), [computer]);
        // A damaged list is reported, never replaced with an empty one.
        std::fs::write(&path, "{").unwrap();
        assert!(change(&path, |_| Ok(())).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn answers_are_read_past_whatever_a_login_file_prints() {
        let output =
            "Welcome!\nION system=Linux\r\nION token=\nsay ION x=1\nION ready={\"a\":\"b=c\"}\n";
        assert_eq!(answer(output, "system"), Some("Linux"));
        assert_eq!(answer(output, "ready"), Some("{\"a\":\"b=c\"}"));
        assert_eq!(answer(output, "token"), None);
        assert_eq!(answer(output, "x"), None);
    }

    #[test]
    fn a_changed_identity_is_never_offered_for_trust() {
        let changed =
            "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.";
        assert!(!is_unknown_host(changed));
        assert!(explain(changed).contains("identity changed"));
        assert!(is_unknown_host(
            "No ED25519 host key is known for host and you have requested strict checking.\nHost key verification failed."
        ));
        assert!(explain("me@host: Permission denied (publickey).").contains("SSH key"));
    }

    /// Everything against a real SSH server and a real daemon. Needs
    /// `ION_TEST_COMPUTER` (user@host), `ION_TEST_COMPUTER_PORT` and
    /// `ION_REMOTE_DAEMON`, and a key that signs in there.
    #[test]
    #[ignore = "Connects to the computer named in ION_TEST_COMPUTER"]
    fn a_real_computer_keeps_its_daemon_when_the_connection_drops() {
        use waku_protocol::{Command as Rpc, ResponsePayload};
        let setting = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("Set {name}"));
        let computer = Computer::new(
            "Test",
            &setting("ION_TEST_COMPUTER"),
            Some(setting("ION_TEST_COMPUTER_PORT").parse().unwrap()),
        )
        .unwrap();
        let build = build("test");
        let machine = match inspect(&computer, &build).unwrap() {
            Found::UnknownHost(keys) => {
                assert!(keys.fingerprints.iter().all(|k| k.contains("SHA256:")));
                trust(&keys).unwrap();
                match inspect(&computer, &build).unwrap() {
                    Found::Ready(machine) => machine,
                    Found::UnknownHost(_) => panic!("Trusted keys were not used"),
                }
            }
            Found::Ready(machine) => machine,
        };
        assert!(machine.target().is_some() && machine.cores.is_some());
        let refused = connect(&computer, &machine, &build).err().unwrap();
        assert_eq!(
            refused.downcast_ref::<NotStarted>(),
            Some(&NotStarted::NotInstalled)
        );
        let archive = std::fs::read(setting("ION_REMOTE_DAEMON")).unwrap();
        install(&computer, &machine, &build, archive).unwrap();
        let (supervisor, link) = connect(&computer, &machine, &build).unwrap();
        let ask = |supervisor: &DaemonSupervisor| {
            supervisor
                .client()
                .request(Uuid::nil(), Uuid::nil(), Rpc::LoadTaskState)
        };
        assert!(matches!(
            ask(&supervisor).unwrap(),
            ResponsePayload::TaskState { .. }
        ));
        // Saving an agent reads the keyring, which a server may not have.
        let agent = serde_json::json!({"kind":"agent","id":Uuid::new_v4(),"name":"Builder",
            "expertise":"","instructions":"Work carefully","provider":"grok","model":null});
        let owner = serde_json::from_value(agent["id"].clone()).unwrap();
        let saved = supervisor.client().request(
            Uuid::nil(),
            Uuid::nil(),
            Rpc::SaveWorkspaceRecord {
                expected_revision: 0,
                record: serde_json::from_value(agent).unwrap(),
            },
        );
        assert!(matches!(
            saved.unwrap(),
            ResponsePayload::WorkspaceControl { .. }
        ));
        // A project comes from Git, says where its code is, and work for an
        // agent this computer does not have is refused before it starts.
        let request = |command| {
            supervisor
                .client()
                .request(Uuid::nil(), Uuid::nil(), command)
        };
        let source = "https://github.com/octocat/Hello-World.git".to_owned();
        let path = match request(Rpc::PrepareProject {
            source: source.clone(),
        }) {
            Ok(ResponsePayload::ProjectFolder { path }) => path,
            other => panic!("{other:?}"),
        };
        let project = waku_protocol::model::Project::from_path(path);
        let project_id = project.id;
        request(Rpc::SaveTaskState {
            projects: vec![project],
            live_session_ids: vec![],
            sessions: vec![],
        })
        .unwrap();
        match request(Rpc::ReadProjectOrigin { project_id }) {
            Ok(ResponsePayload::ProjectOrigin {
                origin: Some(origin),
            }) => assert!(origin.address == source && !origin.unshared),
            other => panic!("{other:?}"),
        }
        let refused = request(Rpc::SaveBoardTask {
            task: waku_protocol::board::BoardTaskEdit {
                id: Uuid::new_v4(),
                project_id,
                goal_id: None,
                parent_id: None,
                title: "Say hello".into(),
                detail: String::new(),
                owner: Some(owner),
            },
            expected_revision: None,
            start: true,
        });
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains("is not installed"), "{refused}");
        let running = || match inspect(&computer, &build).unwrap() {
            Found::Ready(machine) => machine.running,
            Found::UnknownHost(_) => None,
        };
        assert_eq!(running(), Some(build.clone()));

        // Cut the network the way a sleeping laptop does: the tunnel is gone,
        // the daemon is not, and the window finds its way back by itself.
        let before = supervisor.client();
        link.cut.store(true, Ordering::Release);
        let started = Instant::now();
        while !before.is_disconnected() || supervisor.client().is_disconnected() {
            assert!(started.elapsed() < Duration::from_secs(60), "No way back");
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(ask(&supervisor).is_ok());
        assert_eq!(link.trouble(), None);

        // Closing the window leaves the work there running.
        drop((supervisor, link));
        assert_eq!(running(), Some(build.clone()));
        stop(&computer, &machine).unwrap();
        assert_eq!(running(), None);
    }
}
