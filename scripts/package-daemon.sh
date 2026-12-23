#!/usr/bin/env bash
# Pack the daemon alone, for computers Ion reaches over SSH.
# The desktop downloads this file and checks it against the hash beside it.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
target_triple="${1:-$(rustc -vV | sed -n 's/^host: //p')}"
binary="${2:-$target_dir/release/waku-daemon}"
[ -f "$binary" ] || binary="$binary.exe"
output="${3:-$target_dir/release}"
archive="ion-daemon-$target_triple.tar.gz"

mkdir -p "$output"
tar -C "$(dirname "$binary")" -czf "$output/$archive" "$(basename "$binary")"
cd "$output"
if command -v sha256sum >/dev/null; then
  sha256sum "$archive" >"$archive.sha256"
else
  shasum -a 256 "$archive" >"$archive.sha256"
fi
printf 'Created %s\n' "$output/$archive"
