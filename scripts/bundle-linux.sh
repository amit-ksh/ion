#!/usr/bin/env bash

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

target_dir="${CARGO_TARGET_DIR:-target}"
version="$(cargo metadata --no-deps --format-version 1 | sed -n 's/.*"name":"ion","version":"\([^"]*\)".*/\1/p')"
target_triple="$(rustc -vV | sed -n 's/^host: //p')"
package="ion-${version}-${target_triple}"
archive="$target_dir/release/$package.tar.gz"
staging="$(mktemp -d)"
trap 'rm -rf -- "$staging"' EXIT

cargo build --locked --release \
  --package ion --bin ion --bin ion-updater --bin ion_js_repl \
  --package ion-daemon --bin ion-daemon \
  --package ion-computer-use --bin ion_computer_use

package_dir="$staging/$package"
bun scripts/cua-driver.ts bundle "$package_dir/bin" "$package_dir/share/ion" release
install -Dm755 "$target_dir/release/ion" "$package_dir/bin/ion"
install -Dm755 "$target_dir/release/ion-updater" "$package_dir/bin/ion-updater"
install -Dm755 "$target_dir/release/ion-daemon" "$package_dir/bin/ion-daemon"
bun scripts/sandbox-worker.ts "$package_dir/bin" >/dev/null
install -Dm644 resources/linux/sh.ion.desktop \
  "$package_dir/share/applications/sh.ion.desktop"
install -Dm644 resources/linux/self-update-v1 \
  "$package_dir/share/ion/self-update-v1"
install -Dm644 website/public/app-icon.png \
  "$package_dir/share/icons/hicolor/256x256/apps/sh.ion.png"
install -Dm644 LICENSE "$package_dir/share/licenses/ion/LICENSE"

nemo_prefix="${NEMO_SPEECH_PREFIX:-}"
if [ -z "$nemo_prefix" ] || [ ! -x "$nemo_prefix/bin/nemo-speech" ] || \
   [ ! -f "$nemo_prefix/.nemo-speech-install" ] || \
   [ ! -d "$nemo_prefix/lib" ] || \
   [ ! -f "$nemo_prefix/share/licenses/nemo-speech/LICENSE" ]; then
  echo "NEMO_SPEECH_PREFIX must contain a verified NeMo-Speech.cpp 0.1.0 CPU install" >&2
  exit 1
fi
case "$(head -n 1 "$nemo_prefix/.nemo-speech-install")" in
  "0.1.0 linux "*" cpu") ;;
  *) echo "Unexpected NeMo-Speech.cpp release identity" >&2; exit 1 ;;
esac
mkdir -p "$package_dir/bin/nemo-speech"
cp -a "$nemo_prefix"/. "$package_dir/bin/nemo-speech/"
"$package_dir/bin/nemo-speech/bin/nemo-speech" --version | grep -F '0.1.0' >/dev/null

mkdir -p "$(dirname "$archive")"
tar -C "$staging" -czf "$archive" "$package"
printf 'Created %s\n' "$archive"
