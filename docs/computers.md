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
| A task, loop or team | Runs on one computer from start to end |
| Code | Moves between computers through Git, never by itself |
| Sign-ins and keys | Stay on their computer. Ion never copies them |
| The connection | An SSH tunnel to a daemon that listens on `127.0.0.1` only |

A project belongs to the computer whose window you add it in. Everyone in a team
or loop works on the same computer.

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

## Remove it

**Remove** in Settings only forgets the address. To remove the daemon, stop it and
delete `~/.local/share/ion-remote` on that computer. Its tasks are in
`~/.local/share/Waku`, in `~/Library/Application Support/Waku` on macOS, or in
`%LOCALAPPDATA%\Waku` on Windows.
