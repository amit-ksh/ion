# ion-core

`ion-core` is ion's daemon-only runtime. It contains the native session
drivers, provider discovery and model metadata, task persistence, attachment
storage, workspace filesystem and Git services, Computer Use process control,
and daemon-owned settings. It depends on the serializable contract in
[`ion-protocol`](../ion-protocol), but contains no desktop transport or UI.

The transport is an authenticated WebSocket (loopback by default). Requests
have stable UUIDs for idempotency; session events carry monotonically
increasing sequence numbers and runtime-generation IDs. The server keeps a
bounded replay journal, and stale events or commands from a replaced runtime
are ignored.

`DaemonClient` lives in [`ion-client`](../ion-client), which is what ion
Desktop depends on. `serve` and `IonBackend` are used by the `ion-daemon`
binary.

Configuration ownership is explicit:

- the desktop owns `~/.ion/app.json` in Release and checkout-local
  `temp/app.json` in Debug;
- the daemon owns `~/.ion/settings.json`.

Task SQLite rows and durable attachment materializations are daemon-owned as
well. Client-local attachment paths are upload inputs or caches only; provider
prompts and persisted messages use daemon-issued paths and references.
Projectless task directories are daemon-owned too and live beneath
`~/.ion/projects`.

The protocol types use Serde's tagged JSON representation and are exported by
`ion-protocol`, including checked-in TypeScript bindings.
