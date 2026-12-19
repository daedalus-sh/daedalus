#!/usr/bin/env bash
# Writes recorded.json: what Node's validators make of the inputs of the
# machine decisions the controller takes over at 6.3.4 (decisions.rs), each
# case's input as JSON text, so both sides parse the same bytes. Run by the
# real TypeScript in a throwaway node:24 with no network:
#
#   machine.policy             lib/agent/policy-patch.ts `nodePolicyPatch`
#   nodes.save_accessory_name  lib/agent/accessory.ts `accessoryNamePatch`
#   nodes.save_box_providers   server/nodes.ts `boxProviders`, lifted from
#                              the file as it stands (it is not exported)
#   aoe.name                   server/aoe.ts's validator and its handler's
#                              own check, written with the same combinators
#   nodes.grant_santree        server/nodes.ts's validator and the length
#                              check its handler answers without a write
#   nodes.approve_node, nodes.revoke_node, nodes.forget_node  `nodeId`
#
# A case records the decoded value, or that the input was refused (the
# reply is then the empty 500, whatever the message). It also records the
# hardware catalog's ids, which the Rust side holds as a list.
#
# Every value is made up. Run after `app/node_modules` is installed (or name
# another with NODE_MODULES, mounted as an overlay); commit the result with
# any change to either implementation.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC docker.io/library/node:24 \
  bash -ec '
    cat >/tmp/record.mts
    { echo "import { modelPolicies } from \"/w/app/src/lib/providers/policy.ts\""
      awk "/^const boxProviders/{f=1} f{print} f&&/^}/{exit}" /w/app/src/server/nodes.ts
      echo "export { boxProviders }"
    } >/tmp/box.mts
    node_modules/.bin/tsx /tmp/record.mts' >"$here/recorded.json" <<'TS'
import { registerHooks } from 'node:module'
// The module registry is a Vite glob; no validator here reads it.
registerHooks({
  resolve(id, ctx, next) {
    if (ctx.parentURL?.endsWith('/lib/contract/fields.ts') && id === '../modules/registry') {
      return {
        url: `data:text/javascript,${encodeURIComponent('export const isModuleId=()=>false')}`,
        shortCircuit: true,
      }
    }
    return next(id, ctx)
  },
})
type PartKind = 'case' | 'cooler' | 'psu' | 'board' | 'cpu' | 'gpu' | 'memory' | 'disk' | 'machine'
const { nodePolicyPatch } = await import('/w/app/src/lib/agent/policy-patch.ts')
const { accessoryNamePatch } = await import('/w/app/src/lib/agent/accessory.ts')
const { asValidator, int, literal, obj, str, withMessage } = await import(
  '/w/app/src/lib/contract/decode.ts'
)
const { nodeIdField } = await import('/w/app/src/lib/contract/fields.ts')
const { isFinish, partsOfKind } = await import('/w/app/src/lib/hardware/catalog.ts')
const { boxProviders } = await import('/tmp/box.mts')

const ID = '0123456789abcdef'
const WATCH = `${ID}.watch`
const nodeId = asValidator(withMessage(obj({ id: nodeIdField }), 'expected a node id'))
const aoe = (data: unknown) => {
  const d = asValidator(
    withMessage(
      obj({ kind: literal('unit', 'building', 'tech', 'civ', 'map'), id: int, name: str }),
      'expected { kind, id, name }',
    ),
  )(data)
  if (d.id < 0 || d.name.length > 80) throw new Error('an id and a name up to 80 letters')
  return d
}
const grant = (data: unknown) => {
  const d = asValidator(
    withMessage(obj({ id: nodeIdField, fingerprint: str }), 'expected a node id and its key'),
  )(data)
  return d.fingerprint.length > 100 ? { reply: { ok: false, reason: 'That is not a key.' } } : d
}
const validators: Record<string, (d: unknown) => unknown> = {
  'machine.policy': nodePolicyPatch,
  'nodes.save_accessory_name': accessoryNamePatch,
  'nodes.save_box_providers': boxProviders,
  'aoe.name': aoe,
  'nodes.grant_santree': grant,
  'nodes.approve_node': nodeId,
}

const j = JSON.stringify
const policy = (set: unknown, extra: Record<string, unknown> = {}) => j({ id: ID, set, ...extra })
const PIN = {
  version: 'v2026.40.0',
  url: 'https://github.com/lemonade-sdk/lemonade/releases/download/v2026.40.0/lemonade.msi',
  size: 1000,
  sha256: 'a'.repeat(64),
}
const lemonade = (over: Record<string, unknown>) => ({ lemonade: { port: 8000, offer: true, ...over } })
const CASES: [string, string][] = [
  // ── machine.policy ──
  ['machine.policy', policy({ displayName: '  Gaming   PC ' })],
  ['machine.policy', policy({ displayName: '' })],
  ['machine.policy', policy({ displayName: 'x'.repeat(40) })],
  ['machine.policy', policy({ displayName: 'x'.repeat(41) })],
  ['machine.policy', policy({ displayName: 'é'.repeat(40) })],
  ['machine.policy', policy({ displayName: '😀'.repeat(20) })],
  ['machine.policy', policy({ displayName: '😀'.repeat(21) })],
  ['machine.policy', policy({ displayName: 'a\u0007b' })],
  ['machine.policy', policy({ displayName: 'a\u0085b' })],
  ['machine.policy', policy({ displayName: '\ufeffa\u00a0\u2028 b\u3000' })],
  ['machine.policy', policy({ displayName: 'a\tb\nc' })],
  ['machine.policy', policy({ displayName: 5 })],
  ['machine.policy', policy({ name: 'Gaming-PC' })],
  ['machine.policy', policy({ name: ' tower ' })],
  ['machine.policy', policy({ name: '-bad' })],
  ['machine.policy', policy({ name: 'bad-' })],
  ['machine.policy', policy({ name: 'a'.repeat(32) })],
  ['machine.policy', policy({ name: 'a'.repeat(33) })],
  ['machine.policy', policy({ name: '\u212a' })],
  ['machine.policy', policy({ name: 'a_b' })],
  ['machine.policy', policy({ name: '' })],
  ['machine.policy', policy({ pinAddress: true })],
  ['machine.policy', policy({ pinAddress: false })],
  ['machine.policy', policy({ pinAddress: 'yes' })],
  ['machine.policy', policy(lemonade({}))],
  ['machine.policy', policy({ subgen: { port: 9000, offer: false } })],
  ['machine.policy', policy({ providers: { subgen: { port: 9000, offer: false } } })],
  ['machine.policy', policy({ providers: lemonade({ models: { 'Qwen3-8B-GGUF': { alias: ' Qwen-8B ', offer: false, mode: 'chat' } } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { a: { alias: '' }, b: {}, c: { offer: true } } }) })],
  ['machine.policy', '{"id":"0123456789abcdef","set":{"providers":{"lemonade":{"port":8000,"offer":true,"models":{"__proto__":{"alias":"x"},"m":{"alias":"y"}}}}}}'],
  ['machine.policy', policy({ providers: lemonade({ models: { '': { alias: 'x' } } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { ['m'.repeat(200)]: { offer: true } } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { ['m'.repeat(201)]: { offer: true } } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { m: { alias: 'Bad Alias' } } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { m: { alias: 'a'.repeat(64) } } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { m: { mode: 'video' } } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { m: { offer: 'no' } } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { m: null } }) })],
  ['machine.policy', policy({ providers: lemonade({ models: [] }) })],
  ['machine.policy', policy({ providers: lemonade({ models: { m: [] } }) })],
  ['machine.policy', policy({ providers: lemonade({ pin: PIN, wanted: 'start', alwaysOn: true }) })],
  ['machine.policy', policy({ providers: lemonade({ pin: { ...PIN, url: 'https://example.org/x' } }) })],
  ['machine.policy', policy({ providers: lemonade({ pin: { ...PIN, version: '2026.40.0' } }) })],
  ['machine.policy', policy({ providers: lemonade({ pin: { ...PIN, size: 2 ** 31 + 1 } }) })],
  ['machine.policy', policy({ providers: lemonade({ pin: { ...PIN, sha256: 'A'.repeat(64) } }) })],
  ['machine.policy', policy({ providers: lemonade({ pin: { ...PIN, url: `${PIN.url.slice(0, -11)}.hidden` } }) })],
  ['machine.policy', policy({ providers: lemonade({ wanted: 'go' }) })],
  ['machine.policy', policy({ providers: lemonade({ alwaysOn: 'x' }) })],
  ['machine.policy', policy({ providers: lemonade({ port: 0 }) })],
  ['machine.policy', policy({ providers: lemonade({ port: 65536 }) })],
  ['machine.policy', policy({ providers: lemonade({ port: 8000.5 }) })],
  ['machine.policy', policy({ providers: lemonade({ offer: 1 }) })],
  ['machine.policy', policy({ providers: {} })],
  ['machine.policy', policy({ providers: [] })],
  ['machine.policy', policy({ providers: { ollama: {} } })],
  ['machine.policy', policy({ providers: { lemonade: null } })],
  ['machine.policy', policy({ providers: null })],
  ['machine.policy', policy({ claudeWorkdir: '  C:\\work  ' })],
  ['machine.policy', policy({ claudeWorkdir: 'a\nb' })],
  ['machine.policy', policy({ claudeWorkdir: 'a'.repeat(260) })],
  ['machine.policy', policy({ claudeWorkdir: 'a'.repeat(261) })],
  ['machine.policy', policy({ claudeWorkdir: '' })],
  ['machine.policy', policy({ hardware: { case: 'jonsbo-n4', cooler: null, psu: '', finish: 'silver' } })],
  ['machine.policy', policy({ hardware: { case: 'nope' } })],
  ['machine.policy', policy({ hardware: { cooler: 'jonsbo-n4' } })],
  ['machine.policy', policy({ hardware: { finish: 'gold' } })],
  ['machine.policy', policy({ hardware: { board: 'x', case: 'nzxt-s340' } })],
  ['machine.policy', policy({ hardware: {} })],
  ['machine.policy', policy({ hardware: [] })],
  ['machine.policy', policy({ hardware: null })],
  ['machine.policy', policy({ runnersParallel: 1 })],
  ['machine.policy', policy({ runnersParallel: 4 })],
  ['machine.policy', policy({ runnersParallel: 5 })],
  ['machine.policy', policy({ runnersParallel: 2.5 })],
  ['machine.policy', policy({ runnersParallel: '2' })],
  ['machine.policy', policy({ agentPin: '0.40.0' })],
  ['machine.policy', policy({ agentPin: ' 0.41.12 ' })],
  ['machine.policy', policy({ agentPin: '0.39.0' })],
  ['machine.policy', policy({ agentPin: '' })],
  ['machine.policy', policy({ agentPin: '0.38.9' })],
  ['machine.policy', policy({ agentPin: '0.40' })],
  ['machine.policy', policy({ agentPin: '0.40.01' })],
  ['machine.policy', policy({ agentPin: 'v0.40.0' })],
  ['machine.policy', policy({ agentPin: '0.40.0-rc.1' })],
  ['machine.policy', policy({ agentPin: '0.40.0+g1' })],
  ['machine.policy', policy({ agentPin: 40 })],
  ['machine.policy', policy({ agentPin: null })],
  ['machine.policy', j({ id: ID, unset: ['agentPin'] })],
  ['machine.policy', policy({ awakeHold: true, claudeRemoteControl: false, alertLinkDown: true, runners: true })],
  ['machine.policy', policy({ santree: true })],
  ['machine.policy', policy({ santree: false })],
  ['machine.policy', policy({ runners: 'x' })],
  ['machine.policy', policy({ watchName: 'x' })],
  ['machine.policy', policy({ name: 'tower' }, { unset: ['displayName', 'name', 'displayName'] })],
  ['machine.policy', policy({}, { unset: ['bogus'] })],
  ['machine.policy', policy({}, { unset: 'name' })],
  ['machine.policy', policy({ displayName: '' }, { unset: ['name', 'displayName'] })],
  ['machine.policy', policy({})],
  ['machine.policy', j({ id: ID })],
  ['machine.policy', j({ id: ID, set: null, unset: ['awakeHold'] })],
  ['machine.policy', j({ id: ID, set: [], unset: ['awakeHold'] })],
  ['machine.policy', j({ id: ID, set: ['x'] })],
  ['machine.policy', j({ id: ID, set: 'x', unset: ['awakeHold'] })],
  ['machine.policy', j({ id: ID, unset: null })],
  ['machine.policy', j({ id: 'ABC', set: { awakeHold: true } })],
  ['machine.policy', j({ set: { awakeHold: true } })],
  ['machine.policy', j({ id: ID, set: { awakeHold: true }, by: 'someone' })],
  ['machine.policy', 'null'],
  ['machine.policy', '[]'],
  // ── nodes.save_accessory_name ──
  ['nodes.save_accessory_name', j({ id: WATCH, name: '  My   Watch ' })],
  ['nodes.save_accessory_name', j({ id: WATCH, name: '' })],
  ['nodes.save_accessory_name', j({ id: WATCH, name: 'w'.repeat(40) })],
  ['nodes.save_accessory_name', j({ id: WATCH, name: 'w'.repeat(41) })],
  ['nodes.save_accessory_name', j({ id: WATCH, name: 'a\tb' })],
  ['nodes.save_accessory_name', j({ id: WATCH, name: 'a\u0085b' })],
  ['nodes.save_accessory_name', j({ id: WATCH, name: 'a\u007fb' })],
  ['nodes.save_accessory_name', j({ id: WATCH, name: 5 })],
  ['nodes.save_accessory_name', j({ id: ID, name: 'x' })],
  ['nodes.save_accessory_name', j({ id: 'box', name: 'x' })],
  ['nodes.save_accessory_name', j({ id: `${ID}.watch\n`, name: 'x' })],
  ['nodes.save_accessory_name', j({ name: 'x' })],
  ['nodes.save_accessory_name', 'null'],
  ['nodes.save_accessory_name', '5'],
  // ── nodes.save_box_providers ──
  ['nodes.save_box_providers', j({ subgen: { offer: true, alias: ' Whisper-L ' } })],
  ['nodes.save_box_providers', j({ subgen: { offer: false, alias: '' } })],
  ['nodes.save_box_providers', j({ subgen: { offer: true, alias: '   ' } })],
  ['nodes.save_box_providers', j({ subgen: { offer: true, alias: 'bad alias' } })],
  ['nodes.save_box_providers', j({ subgen: { offer: 'yes', alias: 'w' } })],
  ['nodes.save_box_providers', j({ subgen: { offer: true, alias: 5 } })],
  ['nodes.save_box_providers', j({ subgen: { offer: true } })],
  ['nodes.save_box_providers', j({ subgen: null })],
  ['nodes.save_box_providers', j({ subgen: [] })],
  ['nodes.save_box_providers', j({ subgen: { offer: true, alias: 'w', extra: 1 }, other: 2 })],
  ['nodes.save_box_providers', '[]'],
  ['nodes.save_box_providers', 'null'],
  // ── aoe.name ──
  ['aoe.name', j({ kind: 'unit', id: 4, name: 'Archer' })],
  ['aoe.name', j({ kind: 'tech', id: 0, name: '' })],
  ['aoe.name', '{"kind":"civ","id":-0,"name":"x"}'],
  ['aoe.name', j({ kind: 'unit', id: -1, name: 'x' })],
  ['aoe.name', j({ kind: 'unit', id: 1.5, name: 'x' })],
  ['aoe.name', j({ kind: 'unit', id: 2 ** 53, name: 'x' })],
  ['aoe.name', j({ kind: 'unit', id: 2 ** 53 - 1, name: 'x' })],
  ['aoe.name', j({ kind: 'map', id: 1, name: 'n'.repeat(80) })],
  ['aoe.name', j({ kind: 'map', id: 1, name: 'n'.repeat(81) })],
  ['aoe.name', j({ kind: 'map', id: 1, name: '😀'.repeat(40) })],
  ['aoe.name', j({ kind: 'map', id: 1, name: '😀'.repeat(41) })],
  ['aoe.name', j({ kind: 'hero', id: 1, name: 'x' })],
  ['aoe.name', j({ kind: 'unit', id: '1', name: 'x' })],
  ['aoe.name', j({ kind: 'unit', id: 1, name: null })],
  ['aoe.name', j({ kind: 'unit', id: 1, name: 'x', more: true })],
  ['aoe.name', 'null'],
  // ── nodes.grant_santree ──
  ['nodes.grant_santree', j({ id: ID, fingerprint: 'SHA256:abc' })],
  ['nodes.grant_santree', j({ id: ID, fingerprint: 'f'.repeat(100) })],
  ['nodes.grant_santree', j({ id: ID, fingerprint: 'f'.repeat(101) })],
  ['nodes.grant_santree', j({ id: ID, fingerprint: 5 })],
  ['nodes.grant_santree', j({ id: 'x', fingerprint: 'f' })],
  ['nodes.grant_santree', j({ id: ID })],
  // ── a node id ──
  ['nodes.approve_node', j({ id: ID })],
  ['nodes.approve_node', j({ id: ID, extra: 1 })],
  ['nodes.approve_node', j({ id: ID.toUpperCase() })],
  ['nodes.approve_node', j({ id: `${ID}0` })],
  ['nodes.approve_node', j({ id: `${ID}\n` })],
  ['nodes.approve_node', j({})],
  ['nodes.approve_node', 'null'],
]

const cases = CASES.map(([op, text]) => {
  try {
    const value = validators[op](JSON.parse(text))
    return { op, text, ok: true, value: JSON.parse(JSON.stringify(value)) }
  } catch {
    return { op, text, ok: false }
  }
})
const kinds: PartKind[] = ['case', 'cooler', 'psu', 'board', 'cpu', 'gpu', 'memory', 'disk', 'machine']
const catalog = {
  case: partsOfKind('case').map((p) => p.id),
  cooler: partsOfKind('cooler').map((p) => p.id),
  psu: partsOfKind('psu').map((p) => p.id),
  finish: kinds.flatMap((k) => partsOfKind(k)).flatMap((p) => (p.finish ? [p.finish.id] : [])),
}
if (!catalog.finish.every(isFinish)) throw new Error('a finish the catalog does not know')
process.stdout.write(`${JSON.stringify({ catalog, cases }, null, 1)}\n`)
TS
