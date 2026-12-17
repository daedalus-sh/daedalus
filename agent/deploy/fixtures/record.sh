#!/usr/bin/env bash
# Writes exchanges.json: what Node's real TypeScript answers for the deploy
# platform's decisions (record.mts), in a throwaway node:24 with no network.
# The Rust replay (deploy/tests/replay.rs, edge/src/webhook.rs) reads it.
# Needs app/node_modules: pass NODE_MODULES=<dir> to mount one from another
# checkout read-only. Commit the result with any change to either side.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
modules="${NODE_MODULES:-$repo/app/node_modules}"
podman run --rm --network none --log-driver=none \
  -v "$repo:/w:ro" -v "$modules:/w/app/node_modules:ro" -w /w/app \
  docker.io/library/node:24 node_modules/.bin/tsx /w/agent/deploy/fixtures/record.mts \
  >"$here/exchanges.json.new"
mv "$here/exchanges.json.new" "$here/exchanges.json"
echo "wrote $here/exchanges.json ($(grep -c '^{' "$here/exchanges.json") exchanges)"
