#!/usr/bin/env bash
# Writes the recorded exchanges: what Node's real TypeScript answers for the
# deploy platform, in a throwaway node:24 with no network. Each recorder
# writes its own file: record-<area>.mts → <area>.json. The recorders of the
# other fixtures (exchanges, apps, app-tab, create, github-app, icons,
# offbox, scheduler, verbs) went in 6.8.6 with the Node code they ran; their
# JSON is kept as recorded, the reference the Rust answers to.
# The Rust replay (deploy/tests/*.rs, edge/src/webhook.rs) reads them.
# Needs app/node_modules: pass NODE_MODULES=<dir> to mount one from another
# checkout read-only. Commit the result with any change to either side.
# Usage: record.sh [recorder ...]   (default: every record*.mts)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
modules="${NODE_MODULES:-$repo/app/node_modules}"
if [ "$#" -eq 0 ]; then
  set -- "$here"/record*.mts
fi
for recorder in "$@"; do
  name="$(basename "$recorder" .mts)"
  if [ "$name" = record ]; then out=exchanges; else out="${name#record-}"; fi
  podman run --rm --network none --log-driver=none \
    -v "$repo:/w:ro" -v "$modules:/w/app/node_modules:ro" -w /w/app \
    docker.io/library/node:24 node_modules/.bin/tsx "/w/agent/deploy/fixtures/$name.mts" \
    >"$here/$out.json.new"
  mv "$here/$out.json.new" "$here/$out.json"
  echo "wrote $here/$out.json ($(grep -c '^{' "$here/$out.json") exchanges)"
done
