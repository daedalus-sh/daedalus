#!/usr/bin/env bash
# Writes vendors.json: what Node's real collectors answer for the outside
# feeds beside GitHub (PostgreSQL, the browsers, Paper and Mojang, Wube, the
# RDAP registry) over the replies recorded in vendors/, one case per process,
# in a throwaway node:24 with no network. The edge reader's parity test
# (feed/live/vendors.rs) reads it. Run from anywhere once `app/node_modules`
# is installed (NODE_MODULES names another copy); commit the result with any
# change to either implementation.
#
# The app's sources are copied, not run in place, and the copy changes in
# one way only: the game tabs' unexported readers (minecraft.ts latestRelease
# and paperBuilds, factorio.ts fetchFeed, chain and fetchChangelog) are
# exported, so the case runs the tab's own functions without its Loki,
# Prometheus and site reads.
#
# The runner reader imports the node repository, which asks for DATABASE_URL
# at load: it gets an address that is never dialled (no network, no query).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules="${NODE_MODULES:-$repo/app/node_modules}"
podman run --rm --network none --log-driver=none -e TZ=UTC -e DATABASE_URL=postgres://unused.invalid/unused -v "$repo:/w:ro" -v "$modules:/modules:ro" \
  docker.io/library/node:24 bash -ec '
    mkdir -p /tmp/app
    cp -r /w/app/src /w/app/package.json /w/app/tsconfig.json /tmp/app/
    ln -s /modules /tmp/app/node_modules
    printf "\nexport { latestRelease, paperBuilds }\n" >>/tmp/app/src/modules/gaming/data/minecraft.ts
    printf "\nexport { fetchFeed, chain, fetchChangelog }\n" >>/tmp/app/src/modules/gaming/data/factorio.ts
    printf "\nexport { resolvePublic }\n" >>/tmp/app/src/modules/network/data/wireguard.ts
    cp /w/agent/edge/src/feed/fixtures/vendors.mts /tmp/app/vendors.mts
    cd /tmp/app
    for n in $(node_modules/.bin/tsx vendors.mts --list); do
      node_modules/.bin/tsx vendors.mts "$n"
    done >/tmp/cases
    node -e "
      const rows = require(\"fs\").readFileSync(\"/tmp/cases\", \"utf8\").trim().split(\"\n\").map(JSON.parse)
      process.stdout.write(JSON.stringify(rows, null, 1) + \"\n\")"
  ' >"$here/vendors.json.new"
mv "$here/vendors.json.new" "$here/vendors.json"
echo "wrote $here/vendors.json"
