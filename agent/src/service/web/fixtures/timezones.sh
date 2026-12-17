#!/usr/bin/env bash
# Writes timezones.json: what Node answers for `settings.timezones`, computed
# by the real TypeScript (`readTimezones` over export/, `parseZoneTab` over the
# edge cases, decoded as readFile 'utf8' decodes) in a throwaway node:24 with
# no network. The Rust parity test (operations.rs) reads it. Run from anywhere
# after `app/node_modules` is installed; commit the result with any change to
# either implementation.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" -w /w/app \
  -e EXPORT_DIR=/w/agent/src/service/web/fixtures/export docker.io/library/node:24 \
  bash -ec 'cat >/tmp/tz.mts; node_modules/.bin/tsx /tmp/tz.mts' >"$here/timezones.json" <<'TS'
import { readFileSync } from 'node:fs'
import { readTimezones } from '/w/app/src/core/settings/timezones.ts'
import { parseZoneTab } from '/w/app/src/lib/timezones.ts'
const fixtures = '/w/agent/src/service/web/fixtures/'
const requestId = 'd749f630-b585-4fb5-9eb7-143055341681'
const value = await readTimezones()
// dispatch.ts invoke: Response.json({ version: 1, requestId, value: value ?? null })
const reply = JSON.stringify({ version: 1, requestId, value: value ?? null })
const edge = parseZoneTab(readFileSync(fixtures + 'zone-edge.tab', 'utf8'))
process.stdout.write(
  JSON.stringify(
    { requestId, 'zone.tab': { value, reply }, 'zone-edge.tab': { value: edge } },
    null,
    1,
  ) + '\n',
)
TS
echo "wrote $here/timezones.json"
