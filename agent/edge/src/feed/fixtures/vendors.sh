#!/usr/bin/env bash
# Writes vendors.json: what Node's real collectors answer for the outside
# feeds beside GitHub (the browsers, the installers, the board, Apple,
# Lemonade's notes) over the replies recorded in vendors/, one case per
# process, in a throwaway node:24 with no network. The edge reader's parity
# test (feed/live/vendors.rs) reads it. Run from anywhere once
# `app/node_modules` is installed (NODE_MODULES names another copy); commit
# the result with any change to either implementation.
#
# The rows of the feeds whose Node readers 6.2.4 removed (vendors.mts
# RETIRED: PostgreSQL, Paper and Mojang, Wube, RDAP, 1.1.1.1, the Mojang
# profiles) are carried over from the vendors.json already here, unchanged.
#
# The app's sources are copied, not run in place. The runner reader imports
# the node repository, which asks for DATABASE_URL at load: it gets an
# address that is never dialled (no network, no query).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules="${NODE_MODULES:-$repo/app/node_modules}"
podman run --rm --network none --log-driver=none -e TZ=UTC -e DATABASE_URL=postgres://unused.invalid/unused -v "$repo:/w:ro" -v "$modules:/modules:ro" \
  docker.io/library/node:24 bash -ec '
    mkdir -p /tmp/app
    cp -r /w/app/src /w/app/package.json /w/app/tsconfig.json /tmp/app/
    ln -s /modules /tmp/app/node_modules
    cp /w/agent/edge/src/feed/fixtures/vendors.mts /tmp/app/vendors.mts
    cd /tmp/app
    for n in $(node_modules/.bin/tsx vendors.mts --list); do
      node_modules/.bin/tsx vendors.mts "$n"
    done >/tmp/cases
    node -e "
      const fs = require(\"fs\")
      const RETIRED = [\"postgres\", \"minecraft\", \"factorio\", \"registration\", \"resolve\", \"profiles\"]
      const fresh = fs.readFileSync(\"/tmp/cases\", \"utf8\").trim().split(\"\n\").map(JSON.parse)
      const old = JSON.parse(fs.readFileSync(\"/w/agent/edge/src/feed/fixtures/vendors.json\", \"utf8\"))
      // In the order already recorded; a new case goes at the end.
      const byName = new Map(fresh.map((r) => [r.name, r]))
      const rows = old.flatMap((r) => (RETIRED.includes(r.feed) ? [r] : byName.has(r.name) ? [byName.get(r.name)] : []))
      const seen = new Set(rows.map((r) => r.name))
      rows.push(...fresh.filter((r) => !seen.has(r.name)))
      process.stdout.write(JSON.stringify(rows, null, 1) + \"\n\")"
  ' >"$here/vendors.json.new"
mv "$here/vendors.json.new" "$here/vendors.json"
echo "wrote $here/vendors.json"
