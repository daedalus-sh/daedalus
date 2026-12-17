#!/usr/bin/env bash
# Writes feeds.json: what Node answers for `updates.changelog` and
# `updates.nixos_release` over the recorded upstream replies in feeds.mts,
# one case per process, in a throwaway node:24 with no network. The edge
# reader's parity test (feed/live/tests.rs) and the controller's
# (src/service/web/feeds.rs) read it. Run from anywhere once
# `app/node_modules` is installed (NODE_MODULES names another copy); commit
# the result with any change to either implementation.
#
# The app's sources are copied, not run in place: image-repos.ts finds the
# modules' release tables with Vite's `import.meta.glob`, which only Vite
# compiles, so the copy reads the same table from a global feeds.mts fills
# by importing every `src/modules/*/releases.ts`. Nothing else is changed.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules="${NODE_MODULES:-$repo/app/node_modules}"
podman run --rm --network none --log-driver=none -v "$repo:/w:ro" -v "$modules:/modules:ro" \
  docker.io/library/node:24 bash -ec '
    mkdir -p /tmp/app
    cp -r /w/app/src /w/app/package.json /w/app/tsconfig.json /tmp/app/
    ln -s /modules /tmp/app/node_modules
    perl -0pi -e "s{import\.meta\.glob<Record<string, ReleaseSource>>\(\s*\x27\.\./\.\./modules/\*/releases\.ts\x27,\s*\{\s*eager: true,\s*import: \x27releases\x27,\s*\},?\s*\)}{(globalThis as any).__moduleReleases}" \
      /tmp/app/src/lib/dashboard/image-repos.ts
    grep -q __moduleReleases /tmp/app/src/lib/dashboard/image-repos.ts
    cp /w/agent/edge/src/feed/fixtures/feeds.mts /tmp/app/feeds.mts
    cd /tmp/app
    for n in $(node_modules/.bin/tsx feeds.mts --list); do
      node_modules/.bin/tsx feeds.mts "$n"
    done >/tmp/cases
    node -e "
      const rows = require(\"fs\").readFileSync(\"/tmp/cases\", \"utf8\").trim().split(\"\n\").map(JSON.parse)
      process.stdout.write(JSON.stringify(rows, null, 1) + \"\n\")"
  ' >"$here/feeds.json.new"
mv "$here/feeds.json.new" "$here/feeds.json"
echo "wrote $here/feeds.json"
