#!/usr/bin/env bash
# Writes resolve.json: what Node's `nodesForFile` (app lib/repo/nodes.ts) and
# `renderNodesFile` (app lib/nodes-file.ts) make of synthetic `nodes` rows,
# computed by the real TypeScript in a throwaway node:24 with no network. The
# function's own body runs, with only its query swapped for the rows (the
# script fails if that line moves). The Rust parity test (tests.rs) reads it.
# Needs app/node_modules; APP_NODE_MODULES names another copy to mount
# read-only. Commit the result with any change to either side.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../.." && pwd)"
modules="${APP_NODE_MODULES:-$repo/app/node_modules}"
test -x "$modules/.bin/tsx"
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" \
  -v "$modules:/w/app/node_modules:ro" -w /w/app -e DATABASE_URL=postgres://none@127.0.0.1:1/none \
  docker.io/library/node:24 \
  bash -ec 'cat >/tmp/resolve.mts; node_modules/.bin/tsx /tmp/resolve.mts' >"$here/resolve.json" <<'TS'
import assert from 'node:assert/strict'
import { readFileSync, writeFileSync } from 'node:fs'
const source = readFileSync('/w/app/src/lib/repo/nodes.ts', 'utf8')
const start = source.indexOf('export async function nodesForFile()')
assert.ok(start >= 0)
const end = source.indexOf('\n}\n', start)
// Both reads of the approved rows (the controller's, Node's own table) are the
// one swapped line.
const query = [
  "machinesAtController()",
  "    ? (await everyNode()).filter((n) => n.state === 'approved')",
  "    : await db.select().from(nodes).where(eq(nodes.state, 'approved'))",
].join("\n")
const body = source.slice(start, end + 3)
assert.ok(body.includes(query))
writeFileSync(
  '/tmp/fixture.ts',
  [
    "import { isLightOs } from '/w/app/src/lib/agent/light.ts'",
    "import { netNameOf } from '/w/app/src/lib/nodes-file.ts'",
    "import { providersOf } from '/w/app/src/lib/repo/nodes.ts'",
    'let __rows: any[] = []',
    'export function setRows(r: any[]) { __rows = r }',
    body
      .replace(query, "__rows.filter((r) => r.state === 'approved')")
      .replace(': Promise<NodeForFile[]>', ''),
  ].join('\n'),
)
const { setRows, nodesForFile } = await import('/tmp/fixture.ts')
const { renderNodesFile } = await import('/w/app/src/lib/nodes-file.ts')
const row = (id: string, o: Record<string, unknown>) => ({
  id: id.padStart(16, '0'),
  state: 'approved',
  os: 'linux',
  hostname: 'host',
  policy: {},
  ...o,
})
const cases: Record<string, any[]> = {
  empty: [],
  hostnames: [
    row('1', { hostname: 'Alex’s MacBook Pro (2)', os: 'macos' }),
    row('2', { hostname: "Bob's  PC!!", os: 'windows' }),
    row('3', { hostname: '--Ünïcödé--Host--' }),
    row('4', { hostname: 'A'.repeat(31) + ' b-c' }),
    row('5', { hostname: 'x'.repeat(31) + '-y' }),
    row('6', { hostname: 'MacBook Pro de Alex', os: 'macos' }),
  ],
  states: [
    row('a', { state: 'revoked', hostname: 'gone' }),
    row('b', { state: 'pending', hostname: 'waiting' }),
    row('c', { os: 'ios', hostname: 'iPhone' }),
    row('d', { os: 'ipados', hostname: 'iPad' }),
    row('e', { hostname: 'kept', policy: null }),
  ],
  policies: [
    row('f1', { hostname: 'SANTI-PC', os: 'windows', policy: { name: 'gaming-pc', providers: { lemonade: { offer: true } } } }),
    row('f2', { hostname: 'desk', policy: { providers: { lemonade: { port: 14000, offer: true, models: { m: { alias: 'chat' } } } } } }),
    row('f3', { hostname: 'quiet', policy: { providers: { lemonade: { port: 14001 } } } }),
    row('f4', { hostname: 'other', policy: { displayName: 'Shown', providers: { lemonade: { offer: false }, subgen: { offer: true } } } }),
    row('f5', { hostname: 'nulls', policy: { name: null, providers: { lemonade: { port: null, offer: null } } } }),
  ],
}
// Bindings as an assignment left them, carried over each case's machines: one
// on a machine of the case (policies), one on this box, one withdrawn and one
// on a machine that is not there (unassigned, its revision moved on).
const bindings = {
  stt: { machine: "box", kind: "subgen", model: "large-v3", revision: 1 },
  chat: { machine: "00000000000000f2", kind: "lemonade", model: "m", revision: 4 },
  tts: { machine: null, kind: "lemonade", model: "kokoro", revision: 2 },
  gone: { machine: "00000000000000ff", kind: "lemonade", model: "x", revision: 7 },
}
const out: Record<string, unknown> = {}
for (const [name, table] of Object.entries(cases)) {
  setRows(table)
  const rows = await nodesForFile()
  out[name] = { table, rows, bytes: renderNodesFile(rows), bindings, bound: renderNodesFile(rows, bindings) }
}
process.stdout.write(JSON.stringify(out, null, 1) + '\n')
TS
echo "wrote $here/resolve.json"
