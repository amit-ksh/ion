# Releasing ion

ion ships signed in-app updates on macOS, Linux, and Windows, and everything
lives in **this repository's GitHub releases**: no bucket, domain or server.
macOS uses [Sparkle](https://sparkle-project.org); the native Linux and Windows
updaters read architecture-specific feeds and verify artifacts with the same
EdDSA key. One release workflow produces all platform artifacts and feeds.

Apps look at `releases/latest/download/<feed>`, so an update reaches people when
its release is **published and marked Latest**. A release without the feed files
(only an Android app, for example) must therefore not be marked Latest.

> Ion 0.1.25 and older look at the update feed of the original Waku project and
> trust its key. They can never receive an Ion update, so those users have to
> install the next version by hand once.

Once set up, cutting a release is:

```sh
bun run release
```

- Updater code: [`src/updater.rs`](src/updater.rs) — loads the embedded
  Sparkle.framework on macOS and owns the signed native flows on Linux and
  Windows. Available updates appear in the sidebar footer; **Check for
  Updates…** lives in the app menu, and **Automatic updates** lives in
  Settings → General.
- Feed URL + public key: [`resources/Info.plist`](resources/Info.plist)
  (`SUFeedURL`, `SUPublicEDKey`).
- Framework embedding + pinned Sparkle version:
  [`scripts/bundle.sh`](scripts/bundle.sh) (bump `sparkle_version` and
  `sparkle_sha256` together; the distribution is cached under
  `.waku-cache/sparkle/`).
- Release automation: [`scripts/release.ts`](scripts/release.ts),
  [`scripts/appcast.ts`](scripts/appcast.ts),
  [`scripts/changelog.ts`](scripts/changelog.ts).
- GitHub Actions: [`.github/workflows/release.yml`](.github/workflows/release.yml)
  builds Linux (x86_64, arm64), Windows (x86_64, arm64), and macOS archives on
  a `v*` tag — or on a manual **Run workflow**, which takes the version from
  `Cargo.toml` — and opens a draft GitHub release. The macOS part is skipped
  when there is no Apple certificate.

---

## One-time setup

The macOS release runs on [Bun](https://bun.sh) and needs
[`create-dmg`](https://github.com/create-dmg/create-dmg) and the
[GitHub CLI](https://cli.github.com) (`brew install bun create-dmg gh`).

### 1. The update signing key

Updates are signed with an ed25519 key that belongs to Ion alone. The public
half ships in Info.plist as `SUPublicEDKey`; `build.rs` compiles it into the
Windows and Linux apps. The private half is never in the repository.

It is one line of base64 (seed, then public key), the format Sparkle's
`generate_keys -x` writes. The maintainer keeps it in
`~/.ion-operator/update-signing.key`. The release workflow needs it as a secret:

```sh
gh secret set SPARKLE_PRIVATE_KEY < ~/.ion-operator/update-signing.key
```

On a Mac that signs locally, put it into the login keychain once with
`./bin/generate_keys -f update-signing.key` from the Sparkle tools.

> ⚠️ Lose the private key and existing installs can never update again. Keep a
> copy in a password manager.

### 2. Developer ID signing + notarization

Copy `.env.example` to `.env` and replace the signing and analytics
placeholders. Bun loads these values before Cargo compiles the release, so the
analytics endpoint and website ID are embedded in the executable. The script
notarizes with the `NOTARY` keychain profile by default. On a fresh machine:

```sh
cp .env.example .env
xcrun notarytool store-credentials NOTARY \
  --apple-id you@example.com --team-id YOUR_APPLE_TEAM_ID
```

Override the environment with `--signing-identity`, or change the notary
profile with `--notary-profile` / `WAKU_NOTARY_PROFILE`.

---

## Cutting a release

1. **Bump `version` in `Cargo.toml`** — the single source of truth.
   `CFBundleShortVersionString` is the version, and `CFBundleVersion` is
   derived from it (`major*1e6 + minor*1e3 + patch`, so `0.2.0` → `2000`),
   which keeps Sparkle's build-number comparison monotonic without a manual
   counter. Prerelease versions (`-beta.1`) are refused for publishing — the
   appcast serves one stable channel.
2. **Write the release notes** — add a `## [<version>]` section at the top of
   [`CHANGELOG.md`](CHANGELOG.md).
3. **Run it:**
   ```sh
   bun run release
   ```

The script checks that the version is not published yet, builds and signs the
app via `scripts/bundle.sh release`, verifies the bundled JS REPL and
computer-use helper, builds the styled DMG, notarizes and staples DMG + app,
zips the app for Sparkle, attaches the changelog section as release notes,
writes the signed `appcast.xml`, and adds it all to a draft GitHub release.

Test by keeping an older build around, launching it, and choosing
**Check for Updates…**.

### The release workflow

The Release workflow runs two ways:

- **Push a `v*` tag** — the tag must match the `version` in `Cargo.toml`, or the
  run fails before anything builds.
- **Actions → Release → Run workflow** — no tag needed. The run releases
  whatever `Cargo.toml` says and drafts it as `v<version>`; that tag is created
  at the built commit when you publish the draft.

macOS CI runs `bun run release --local`, which signs, notarizes, and writes the
same artifacts as a local release:

- `Waku-<version>.dmg`
- `Waku-<version>.zip`
- `appcast.xml` (Sparkle-signed)

Linux CI adds:

- `waku-<version>-x86_64-unknown-linux-gnu.tar.gz`
- `waku-<version>-aarch64-unknown-linux-gnu.tar.gz`
- `appcast-linux-x86_64.xml`, `appcast-linux-aarch64.xml`
- `latest-linux.txt` — the version `install.sh` resolves "latest" to

Windows CI adds:

- `Waku-<version>-x86_64-Setup.exe`
- `Waku-<version>-aarch64-Setup.exe`
- `waku-<version>-x86_64-pc-windows-msvc.zip` (portable)
- `waku-<version>-aarch64-pc-windows-msvc.zip` (portable)
- `appcast-windows-x86_64.xml`, `appcast-windows-aarch64.xml`
- `latest-windows.txt` — the version the download page resolves "latest" to

[`scripts/bundle-windows.ts`](scripts/bundle-windows.ts) builds both, driving
[`resources/windows/waku.iss`](resources/windows/waku.iss) through Inno Setup's
`ISCC`. The installer is **per-user** (`PrivilegesRequired=lowest`,
`%LOCALAPPDATA%\Programs\Waku`) — no elevation, which is exactly what lets the
updater re-run it silently. The script signs the two executables and the
installer with Authenticode when `WINDOWS_CERTIFICATE` and
`WINDOWS_CERTIFICATE_PASSWORD` are set, and packages them unsigned otherwise,
so a fork without a certificate can still cut a release at the cost of a
SmartScreen warning.

Windows CI installs the pinned NeMo-Speech.cpp 0.1.0 CPU release after upstream
SHA-256 verification. Both installer and portable ZIP bundle its `bin/` and
`share/` trees, including third-party notices. A local release build needs the
same CPU installation at `%LOCALAPPDATA%\Programs\NeMoSpeech`, or its prefix in
`NEMO_SPEECH_PREFIX`. The Nemotron model is downloaded by ion on first Dictate.

**Never change `AppId` in `waku.iss`.** It is how Windows recognizes an
existing install; a new one turns every update into a second copy in
Add/Remove Programs.

#### The native Windows and Linux update feeds

Windows and Linux have no Sparkle, so [`src/updater.rs`](src/updater.rs) runs
the same contract itself: fetch the appcast, compare versions, download, and
verify the EdDSA signature. Windows hands the installer to Inno Setup with
`/SILENT`. Linux safely unpacks the tarball beside the managed user-local
prefix, then `waku-updater` swaps it after the app's normal quit saves and
rolls back if the replacement cannot open its main window.

- **One feed per architecture.** A Sparkle appcast cannot say which binary an
  item is for, and the client picks its feed at compile time.
- **Same key as macOS.** `build.rs` reads `SUPublicEDKey` out of
  `resources/Info.plist` and compiles it in, so the three platforms cannot
  drift onto different keys.
- [`scripts/appcast-windows.ts`](scripts/appcast-windows.ts) and
  [`scripts/appcast-linux.ts`](scripts/appcast-linux.ts) sign the feeds in the
  draft-release job — the only one holding all native artifacts. They sign
  with Node's Ed25519 over the same `SPARKLE_PRIVATE_KEY`, and refuse to run
  when the key does not derive `SUPublicEDKey` (signing with the wrong key
  ships a feed the app rejects).
- The step pulls the feeds of the latest release first and merges, so
  previously published releases keep their entries.

To release Windows from a PC instead of the workflow, build with
`bun scripts/bundle-windows.ts`, then sign the feed for the folder that holds
`ion-<version>-x86_64-Setup.exe` and attach both files to the `v<version>`
release:

```sh
SPARKLE_PRIVATE_KEY="$(cat ~/.ion-operator/update-signing.key)" \
  bun scripts/appcast-windows.ts target/release <version>
```

Both Linux jobs run on **Ubuntu 22.04**, and that choice is load-bearing: the
binaries link against the build machine's glibc, so the runner sets the oldest
distribution ion can start on (2.35 — Ubuntu 22.04, Debian 12, Fedora 36).
Moving those jobs to a newer runner silently drops support for everything
older.

The workflow opens (or updates) a **draft** GitHub release with those files and
the matching `CHANGELOG.md` section. Publishing it as Latest is what makes the
update visible to people's apps.

Configure these repository secrets first:

| Secret | Purpose |
| --- | --- |
| `WAKU_ANALYTICS_ENDPOINT` | embedded in every desktop CI build |
| `WAKU_ANALYTICS_WEBSITE_ID` | embedded in every desktop CI build |
| `WAKU_SIGNING_IDENTITY` | Developer ID identity selector |
| `APPLE_CERTIFICATE` | base64-encoded Developer ID Application `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | password for that `.p12` |
| `APPLE_ID` | Apple ID used by `notarytool` |
| `APPLE_APP_SPECIFIC_PASSWORD` | app-specific password for that Apple ID |
| `APPLE_TEAM_ID` | Developer Team ID |
| `SPARKLE_PRIVATE_KEY` | EdDSA private key for `generate_appcast` |
| `WINDOWS_CERTIFICATE` | optional; base64-encoded Authenticode `.pfx` |
| `WINDOWS_CERTIFICATE_PASSWORD` | optional; password for that `.pfx` |

### Options

| Flag / Env | Default | Purpose |
| --- | --- | --- |
| `--local` | — | build, notarize, and write the DMG + zip without publishing |
| `--force` | — | replace the files of a published release |
| `--adhoc`, `--skip-notarize` | — | local test builds (imply `--local`) |
| `--skip-build` | — | reuse existing release binaries |
| `--build-number <n>` / `WAKU_BUILD_NUMBER` | derived | `CFBundleVersion` override |
| `WAKU_DOWNLOAD_URL_PREFIX` | the `v<version>` release | base URL in the appcast |
| `SPARKLE_BIN` | the `.waku-cache` copy | Sparkle tools directory |

---

## Notes

- **Two artifacts per release:** the notarized `.dmg` (what people download)
  and a `.zip` (what Sparkle installs). Only the zip appears in the appcast;
  point download buttons at the DMG.
- **Debug builds never update themselves.** `Updater::init` returns `None`
  under `debug_assertions`, so the dev watcher's app can't offer to replace
  itself with a production ion. Set `WAKU_FORCE_UPDATER=1` to exercise the
  real Sparkle flow from a debug bundle anyway. A bare `cargo run` binary has
  no embedded framework and also degrades to no updater. For UI-only testing,
  start the watcher with `WAKU_PREVIEW_UPDATE=1`; the sidebar immediately
  shows an available update and clicking it changes to the spinner without
  installing anything. The preview flag fakes only that sidebar result;
  **Check for Updates…** still uses the embedded Sparkle framework and its
  real standard window.
- **Automatic and explicit checks have separate presentation.** Scheduled
  checks stay silent until the sidebar update button appears. Choosing
  **Check for Updates…** promotes an existing silent result into Sparkle's
  standard updater window, or shows its checking progress while an automatic
  check finishes. With no automatic session active, it starts Sparkle's
  standard user-initiated check directly.
- **First-run consent:** Sparkle shows its one-time "check automatically?"
  prompt on the second launch. The Settings → General toggle reads and writes
  the same persisted value.
- **ion isn't sandboxed**, so Sparkle's XPC services are unnecessary;
  `bundle.sh` strips them (plus headers/modules) from the embedded framework
  and re-signs the rest with the app's identity — hardened-runtime library
  validation requires the identities to match.
- **Platform artifacts:** keep every file name platform-tagged, because the
  feeds, the workflow and remote computers find files by name. Each native
  client updates from `appcast-<platform>-<arch>.xml`. `src/updater.rs` is the
  per-platform seam, and everything
  mac-specific in the existing release pipeline lives behind the Darwin guard
  in `scripts/release.ts` plus `scripts/bundle.sh`.
