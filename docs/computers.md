# Other computers

Run agents on another PC or a rented server. Each computer opens in its own
window, so several can work at the same time.

## Add one

1. Make sure `ssh you@server` signs in from a terminal **without asking for a
   password**. Ion uses your own SSH setup, including names in `~/.ssh/config`.
2. In Settings → Daemon → Computers, add its address and choose **Open**.
3. The first time, compare the fingerprints with the ones on that computer and
   trust them. If its identity changes later, Ion refuses to connect.
4. Let Ion install its daemon there. It goes into
   `~/.local/share/ion-remote`, needs no administrator rights and opens no port
   to the network.
5. In the new window, add a project: a folder on that computer, or a Git address
   to clone into `~/ion-projects`.

It needs Linux (x86_64 or arm64), a Mac with Apple silicon, or Windows 10 or later.
Install the agents you want to use there, and sign in to them there.

A server usually has no keyring, and Ion works without one. Only saving a key in
Ion there, such as one for a model service, needs it: install `libsecret-tools`.

### A Windows PC

Windows does not accept SSH until you turn it on. On that PC, open PowerShell as
administrator:

```powershell
Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
Set-Service sshd -StartupType Automatic
Start-Service sshd
```

Then add your public key (`~/.ssh/id_ed25519.pub` on this computer) as one line to:

- `C:\Users\<you>\.ssh\authorized_keys`, for an ordinary account;
- `C:\ProgramData\ssh\administrators_authorized_keys`, for an administrator. Only
  administrators and the system may have access to this file:
  `icacls C:\ProgramData\ssh\administrators_authorized_keys /inheritance:r /grant Administrators:F /grant SYSTEM:F`

Good to know:

- Keep the PC from sleeping while agents work.
- Agents run without a window. You see them only in Ion.
- Windows does not open its Credential Manager to someone connected over SSH, so
  keys for model services cannot be saved there from Ion. Claude Code and Codex
  keep their own sign-ins and work.

## What stays where

| | |
| --- | --- |
| A task, loop or team in a window | Runs on that window's computer from start to end |
| Code | Moves through Git, or with the work you give to an agent there |
| Sign-ins and keys | Stay on their computer. Ion never copies them |
| The connection | An SSH tunnel to a daemon that listens on `127.0.0.1` only |

A project belongs to the computer whose window you add it in.

## Let agents work there

Without opening a window, an agent on this computer's board, in a workflow or in
the [agency](agency.md) can do its work on another computer. Choose it under
**Works on** in the agent's form, or for a whole crew at **Who is on it** on the
Agency page. Open the computer once from **Settings → Daemon** first, so that
Ion is there.

1. Ion sends the project's files as they are now, without history. Later it sends
   only what changed. Files Git ignores, such as `.env`, stay here.
2. The agent runs there with that computer's own sign-in. You see its words as
   they come, and can answer or stop it as always.
3. When it is done, its changes are in the task's own copy here, ready for you or
   its lead to review. Its copy over there is removed.

Close Ion or let this computer sleep: the work goes on. When Ion is back, it
collects the result. If that computer restarts in the middle, the task waits for
you.

- The project needs version history. Ion adds it when an agency starts.
- A project may be up to 1 GB, without ignored files.
- Dependencies such as `node_modules` are not sent. The agent installs them.
- Teams that work in one run together need one computer. Give them board tasks
  instead.

## Choose where a new task runs

Write the task, open the menu below it that says **Local**, and pick a computer under
**Start on another computer**. Its window opens with your text in place, ready to
send.

- The code comes from the project's `origin` address in Git, which must start with
  `https://` or be an SSH address. Any password or token in it is left out, so that
  computer needs its own access to the repository.
- A copy of the project that is already there is used as it is. Otherwise Ion
  clones it.
- Work you have not pushed is not there, and Ion says so. Attached files are not
  sent.

## What a computer has

While its window is open, Settings → Daemon lists that computer's agents, their
sign-ins, its projects, its cores and memory, and how many tasks are working.

A team, loop or board task checks first that every agent it needs is installed,
turned on and signed in, and that the project folder exists. If something is
missing, it says what and does not start.

## Closing the app, or losing the connection

Work on the other computer goes on. While it cannot be reached, the window says
so and leaves its tasks as they were, because their state is unknown. When the
connection is back, the window asks for what it missed. Nothing is sent twice.

If that computer restarts, the window starts the daemon again once it answers.
Interrupted steps wait for you before they run again.

## Updates

A daemon must match the app. If another version is running there, Ion asks first,
because updating stops the work in progress on that computer.

## Without a published download

Pack a daemon yourself and point the app at it:

```sh
cargo build --release -p waku-daemon
scripts/package-daemon.sh
ION_REMOTE_DAEMON=target/release/ion-daemon-<target>.tar.gz
```

A Windows PC can build the one for Linux too, with
[zig](https://ziglang.org/download/) and
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild). It runs on any
x86_64 Linux:

```sh
cargo zigbuild --release -p waku-daemon --target x86_64-unknown-linux-musl
scripts/package-daemon.sh x86_64-unknown-linux-musl target/x86_64-unknown-linux-musl/release/waku-daemon
```

## Remove it

**Remove** in Settings only forgets the address. To remove the daemon, stop it and
delete `~/.local/share/ion-remote` on that computer. Its tasks are in
`~/.local/share/Waku`, in `~/Library/Application Support/Waku` on macOS, or in
`%LOCALAPPDATA%\Waku` on Windows.
