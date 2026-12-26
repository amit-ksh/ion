# ion Mobile

## Android download

The current sideload build is [Ion 1.0.2 for ARM64](https://github.com/amit-ksh/ion/releases/download/v0.1.24/ion-android-1.0.2-arm64.apk), version code 3, for Android API 24+. Its installation as an update and nonvisual startup were checked on a Moto G32 running Android 13. The launcher name is **Ion**; all launcher, round, adaptive and themed icons now use the current Ion mark. Both pairing forms include **Scan to pair**. The signing identity is retained. Open the downloaded APK in Files and install it over the existing app; no uninstall or data clearing is needed.

The APK uses the existing test certificate. Verify it against the adjacent [SHA-256 file](https://github.com/amit-ksh/ion/releases/download/v0.1.24/ion-android-1.0.2-arm64.apk.sha256). The internal package ID remains `sh.waku.mobile` for update and data compatibility. See [release verification](../../docs/android-release-1.0.2.md).

Expo client for connecting to one or more remote ion daemons from iOS,
Android.

## Run

From the repository root:

```sh
bun install
bun --filter @waku/mobile ios
bun --filter @waku/mobile android
```

## Connect

In ion Desktop, enable the remote daemon and copy its WebSocket address and
token. Add those values in the mobile app. Use `wss://` outside a trusted LAN
or private tailnet; the token grants full control of the daemon host.

Saved profile metadata stays in app storage. On iOS and Android, daemon tokens
are stored separately in the device keychain through Expo SecureStore.

### Scan to pair

Both the onboarding pairing sheet and **Paired desktops → Pair desktop** offer
**Scan to pair**. Camera access is requested when you choose to allow it. Scanning
fills the form; review the desktop address and tap **Add** to connect. Cancel or
deny camera access to keep entering the details manually.

On the updated desktop app, open **Settings → Daemon**, enable the managed
daemon listener, apply any pending changes, then choose **Show pairing QR**.
Keep the phone and desktop on the same private network. The desktop prefers
its current private network address and falls back to the displayed hostname.
The QR contains the daemon's full-control token; show it only to your own phone.
Hide it when done. Changing the listener or token clears the code.

For older desktop builds, `bun scripts/mobile-pairing.ts` from the repository
root remains available as an offline browser helper. Open its printed localhost
URL on the desktop, paste the WebSocket address and token from **Settings →
Daemon**, then choose **Show pairing QR**. Encoding stays in browser memory;
no external QR service is used.

The scanner accepts versioned JSON
`{"type":"ion-pairing","version":1,"name":"Desktop","address":"ws://192.168.1.5:4096","token":"YOUR_TOKEN"}`
or `ion://pair?address=...&token=...&name=...` with percent-encoded values.
Public addresses require `wss://`. Away from home, a private network such as
Tailscale reaches the same desktop without opening it to the internet.

### Local Android release preparation

Before invoking Gradle on an existing generated Android directory, run
`bun run --cwd apps/mobile android:prepare`. This synchronizes the launcher,
adaptive and themed icon resources, version and native plugins with `app.json`.
Changing the PNG source alone does not update a previously generated Android
project. Verify actual resources with `python scripts/check-android-icons.py`
and verify the final APK with `python scripts/check-android-icons.py path/to/app.apk`.

Phone microphone dictation sends a short recording to the **selected daemon**
for local NeMo-Speech.cpp transcription, then inserts editable text. To use
desktop ASR, select the desktop daemon and install its ASR runtime/model. The
phone asks for microphone and transfer consent when you tap the mic; Discard
sends no audio. See the [Milestone 7 setup and review](../../docs/ai-ide-plan/14-phone-asr-cloud-execution.md).

The phone talks only to a daemon you paired it with. There is no Ion account
and no server in between, so it learns about new questions while it is open and
gets no push messages.

### Installable phone builds

`eas.json` has a `preview` profile for an installable test build. With the
Expo EAS CLI installed and signed into the owner's account, run these from
`apps/mobile` after linking the project with `eas init`:

```sh
eas build --platform android --profile preview
eas device:create
eas build --platform ios --profile preview
```

The iOS device registration is needed only for an iOS preview build; register
the device before starting that build. EAS will ask the account owner to set
up signing credentials. Follow its build link to install on the phone. The
`production` profile is reserved for a later store/submission build. See the
[Expo internal distribution guide](https://docs.expo.dev/build/internal-distribution/)
for platform requirements.

ion is licensed under the repository's GNU GPL v3.0-only license.

## Local dictation

The task microphone records up to 60 seconds and sends the WAV to the selected paired desktop for local NVIDIA Parakeet TDT-CTC 110M recognition. Keep that desktop online. Prepare the approximately 146 MB model in desktop Settings → Models & Speech, or wait for the first-use download. No speech-service endpoint or token is required. See [local dictation scope and acceptance](../../docs/ai-ide-plan/116-110m-and-serverless-implementation.md).
