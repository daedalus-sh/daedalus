#!/usr/bin/env bash
# Writes reports.json: what Node answers for `communications.bridge_report`
# and `communications.matrix_report` over each synthetic status file under
# reports/, computed by the real TypeScript (`readBridge` and `readMatrix`
# through `readSnapshot`) at a fixed clock, in a throwaway node:24 with no
# network. The Rust parity test (reports.rs) reads it. The files are made up:
# no real mailbox or chat goes in here. Run after `app/node_modules` is
# installed (or name another with NODE_MODULES, mounted as an overlay);
# commit the result with any change to either implementation.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC docker.io/library/node:24 \
  bash -ec 'cat >/tmp/reports.mts; node_modules/.bin/tsx /tmp/reports.mts' >"$here/reports.json" <<'TS'
import { readdirSync } from 'node:fs'
import { readBridge } from '/w/app/src/modules/communications/data/bridge.ts'
import { readMatrix } from '/w/app/src/modules/communications/data/matrix.ts'
import { readSnapshot } from '/w/app/src/host/contract/snapshot.ts'
const dir = '/w/agent/src/service/web/fixtures/reports/'
const now = Date.parse('2026-12-17T10:00:00Z')
Date.now = () => now
console.error = () => {}
const requestId = '5d9d7c51-8a7e-4b47-9d5c-0d0f2f8e2a41'
const readers = {
  bridge: ['PROTON_BRIDGE_STATUS_FILE', readBridge],
  matrix: ['MATRIX_STATUS_FILE', readMatrix],
} as const
const cases: Record<string, string> = {}
let reply = ''
for (const [kind, [name, read]] of Object.entries(readers)) {
  const run = (env: Record<string, string>) =>
    read({ env: (key: string) => env[key], snapshot: readSnapshot } as never)
  cases[`${kind}/unbound`] = JSON.stringify(await run({}))
  cases[`${kind}/missing`] = JSON.stringify(await run({ [name]: dir + kind + '/absent.json' }))
  cases[`${kind}/directory`] = JSON.stringify(await run({ [name]: dir + kind }))
  for (const file of readdirSync(dir + kind).sort()) {
    const value = await run({ [name]: dir + kind + '/' + file })
    cases[`${kind}/${file}`] = JSON.stringify(value)
    // dispatch.ts invoke: Response.json({ version: 1, requestId, value: value ?? null })
    if (kind === 'bridge' && file === 'full.json')
      reply = JSON.stringify({ version: 1, requestId, value: value ?? null })
  }
}
process.stdout.write(JSON.stringify({ now, requestId, reply, cases }, null, 1) + '\n')
TS
echo "wrote $here/reports.json"
