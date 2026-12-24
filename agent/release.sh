#!/usr/bin/env bash
# What a release says it is, and its signature: the files the updater reads
# (src/node/update/feed.rs). The workflow's release job and the update's test
# (e2e-update.sh) both write them here, so what is tested is what ships.
#
#   release.sh manifest <dist> <agent-v…> [target…]
#       <dist>/about.json: the name people see beside the build updates compare
#       <dist>/release.json: every asset's target, role, name, SHA-256 and size;
#       each one must be there. With targets named, only those.
#   release.sh sign <dist> <key.pem>
#       <dist>/release.json.sig, and what was signed as signed.bin beside <dist>
#
# An agent from before about.json reads its entry as a role it does not know,
# and leaves it. Never add a field to release.json itself: those agents refuse
# a manifest that has one they do not know.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"

entry() { # dist target role name
  jq -n --arg target "$2" --arg role "$3" --arg name "$4" \
    --arg sha256 "$(sha256sum "$1/$4" | cut -d' ' -f1)" \
    --argjson size "$(stat -c %s "$1/$4")" \
    '{target: $target, role: $role, name: $name, sha256: $sha256, size: $size}'
}

manifest() {
  local dist="$1" tag="$2" build target role name
  shift 2
  build="${tag#agent-v}"
  jq --arg build "$build" '{release, build: $build}' "$root/agent/names/names.json" >"$dist/about.json"
  while read -r target role name; do
    if [ $# -gt 0 ] && [ "$target" != any ] && [[ " $* " != *" $target "* ]]; then continue; fi
    [ -f "$dist/$name" ] || { echo "$dist/$name is missing" >&2; return 1; }
    entry "$dist" "$target" "$role" "$name"
  done >"$dist/entries.json" <<'LIST'
x86_64-pc-windows-msvc service daedalus-agent-x86_64-pc-windows-msvc.exe
x86_64-pc-windows-msvc tray daedalus-agent-tray-x86_64-pc-windows-msvc.exe
universal-apple-darwin bundle daedalus-agent-universal-apple-darwin.app.zip
universal-apple-darwin installer daedalus-agent-macos.dmg
x86_64-unknown-linux-musl service daedalus-agent-x86_64-unknown-linux-musl
aarch64-unknown-linux-musl service daedalus-agent-aarch64-unknown-linux-musl
x86_64-unknown-linux-gnu tray daedalus-agent-tray-x86_64-unknown-linux-gnu
any about about.json
LIST
  jq -s --arg version "$build" --arg tag "$tag" \
    '{product: "daedalus-agent", version: $version, tag: $tag, assets: .}' \
    "$dist/entries.json" >"$dist/release.json"
  rm "$dist/entries.json"
}

sign() {
  local dist="$1" key="$2" signed
  signed="$(dirname "$dist")/signed.bin"
  # The manifest, under its own context (src/node/update/signature.rs).
  { printf 'daedalus-agent release manifest v1\000'; cat "$dist/release.json"; } >"$signed"
  openssl pkeyutl -sign -inkey "$key" -rawin -in "$signed" -out "$dist/release.json.sig"
  [ "$(stat -c %s "$dist/release.json.sig")" = 64 ] || {
    echo "the manifest signature is not 64 bytes" >&2
    return 1
  }
}

case "${1-}" in
manifest | sign) "$@" ;;
*)
  echo "usage: release.sh manifest <dist> <tag> [target…] | sign <dist> <key.pem>" >&2
  exit 2
  ;;
esac
