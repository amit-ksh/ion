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

It needs Linux (x86_64 or arm64) or a Mac with Apple silicon. Install the agents you want to use
there, and sign in to them there.

A server usually has no keyring, and Ion works without one. Only saving a key in
Ion there, such as one for a model service, needs it: install `libsecret-tools`.

## What stays where

| | |
| --- | --- |
| A task, loop or team | Runs on one computer from start to end |
| Code | Moves between computers through Git, never by itself |
| Sign-ins and keys | Stay on their computer. Ion never copies them |
| The connection | An SSH tunnel to a daemon that listens on `127.0.0.1` only |

A project belongs to the computer whose window you add it in. To move work,
push the branch on one computer and open the project on the other.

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
`~/.local/share/Waku`, or `~/Library/Application Support/Waku` on macOS.
