#!/usr/bin/env bash
# Writes reconciled.json: what Node's gateway sync does to a gateway
# (host/gateway-sync.ts `reconcile` and `syncInventory`), run by the real
# TypeScript in a throwaway node:24 with no network, against a gateway in
# memory. Each scenario is a run of steps on one gateway; a step may make
# `add` refuse, lose its reply or do nothing, or age a row first. Recorded
# per step: the calls made, the summary or the error, and the rows after.
# litellm.rs's tests replay every step on the same fake and must make the
# same calls, in the same order, and leave the same rows (so the revisions
# the two stamp are equal too).
#
# Every value is made up; the database URL only lets the modules load (no
# connection is made: --network none). Run after `app/node_modules` is
# installed (or name another with NODE_MODULES, mounted as an overlay);
# commit the result with any change to either implementation.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC -e DATABASE_URL=postgres://nobody@127.0.0.1:1/none docker.io/library/node:24 \
  bash -ec 'cat >/tmp/record.mts; node_modules/.bin/tsx /tmp/record.mts' >"$here/reconciled.json" <<'TS'
const { reconcile, syncInventory } = await import('/w/app/src/host/gateway-sync.ts')

type Row = {
  id: string
  dbModel: boolean
  modelName: string
  upstream: string
  apiBase: string | null
  timeout: number | null
  modelInfo: Record<string, unknown>
  tag: { node: string; kind: string; id: string; rev: string | null } | null
}
type Policies = Record<string, { alias?: string; offer?: boolean; mode?: string }>
const PC = '0123456789abcdef'
const MAC = 'fedcba9876543210'
const provider = (machine: string, kind: string, base: string, offered = true) => ({
  machine,
  machineName: machine,
  os: 'linux',
  kind,
  base,
  offered,
  ui: null,
})
const pc = provider(PC, 'lemonade', 'http://pc.lan:13305')
const model = (id: string, mode = 'chat', more: Record<string, unknown> = {}) => ({
  id,
  labels: [],
  mode,
  supportsTools: false,
  supportsVision: false,
  downloaded: true,
  sizeGb: null,
  recipe: null,
  ...more,
})
const reading = (models: unknown[], reachable = true, loaded: unknown[] = []) => ({
  reachable,
  health: { loaded },
  models,
})
const configRow = (name: string, upstream: string): Row => ({
  id: `cfg-${name}`,
  dbModel: false,
  modelName: name,
  upstream,
  apiBase: 'http://pc.lan:13305/api/v1',
  timeout: 600,
  modelInfo: { id: `cfg-${name}`, db_model: false, mode: 'chat' },
  tag: null,
})

type Step = {
  readings: { provider: ReturnType<typeof provider>; reading: ReturnType<typeof reading> }[]
  policies: Record<string, Policies>
  /** `add` throws before adding, adds then throws, or does nothing. */
  fault?: 'refuse' | 'lost' | 'noop'
  /** Before the step: the row at this index turns static, or loses its rev. */
  age?: { row: number; to: 'static' | 'norev' }
}
const scenarios: { name: string; rows: Row[]; steps: Step[] }[] = [
  {
    name: 'creates, keeps, renames and deletes only what it made',
    rows: [configRow('gemma', 'openai/G')],
    steps: [
      {
        readings: [{ provider: pc, reading: reading([model('G'), model('K', 'audio_speech')]) }],
        policies: { [`${PC}/lemonade`]: { G: { alias: 'gemma' } } },
      },
      {
        readings: [{ provider: pc, reading: reading([model('G'), model('K', 'audio_speech')]) }],
        policies: { [`${PC}/lemonade`]: { G: { alias: 'gemma' } } },
      },
      {
        readings: [{ provider: pc, reading: reading([model('G')]) }],
        policies: { [`${PC}/lemonade`]: { G: { alias: 'gemma-4' } } },
      },
    ],
  },
  {
    name: 'a refused add, a lost reply, then the replay settles without a second add',
    rows: [],
    steps: [
      { readings: [{ provider: pc, reading: reading([model('G')]) }], policies: {} },
      {
        readings: [{ provider: pc, reading: reading([model('G')]) }],
        policies: { [`${PC}/lemonade`]: { G: { alias: 'new-name' } } },
        fault: 'refuse',
      },
      {
        readings: [{ provider: pc, reading: reading([model('G')]) }],
        policies: { [`${PC}/lemonade`]: { G: { alias: 'new-name' } } },
        fault: 'lost',
      },
      {
        readings: [{ provider: pc, reading: reading([model('G')]) }],
        policies: { [`${PC}/lemonade`]: { G: { alias: 'new-name' } } },
      },
    ],
  },
  {
    name: 'no removal without a read-back, and a tag on a static route',
    rows: [],
    steps: [
      { readings: [{ provider: pc, reading: reading([model('G')]) }], policies: {} },
      {
        readings: [{ provider: pc, reading: reading([model('G')]) }],
        policies: { [`${PC}/lemonade`]: { G: { alias: 'changed' } } },
        fault: 'noop',
      },
      { readings: [], policies: {}, age: { row: 0, to: 'static' } },
    ],
  },
  {
    name: 'a mode change, a route before revs, a loaded context',
    rows: [],
    steps: [
      {
        readings: [{ provider: pc, reading: reading([model('vllm-d3-nano')], true, [{ id: 'vllm-d3-nano', maxContext: 65536 }]) }],
        policies: {},
      },
      {
        readings: [{ provider: pc, reading: reading([model('vllm-d3-nano', 'decisions')]) }],
        policies: {},
      },
      { readings: [{ provider: pc, reading: reading([model('vllm-d3-nano', 'decisions')]) }], policies: {}, age: { row: 0, to: 'norev' } },
      { readings: [{ provider: pc, reading: reading([model('vllm-d3-nano', 'decisions')]) }], policies: {} },
    ],
  },
  {
    name: 'asleep keeps, switched off drops, a refusal drops, gone drops',
    rows: [],
    steps: [
      {
        readings: [
          { provider: pc, reading: reading([model('G'), model('H')]) },
          { provider: provider(MAC, 'ollama', 'http://mac.lan:11434'), reading: reading([model('M')]) },
        ],
        policies: {},
      },
      {
        readings: [
          { provider: pc, reading: reading([], false) },
          { provider: provider(MAC, 'ollama', 'http://mac.lan:11434'), reading: reading([model('M')]) },
        ],
        policies: {},
      },
      {
        readings: [
          { provider: pc, reading: reading([model('G'), model('H')], false) },
          { provider: provider(MAC, 'ollama', 'http://mac.lan:11434', false), reading: reading([model('M')]) },
        ],
        policies: { [`${PC}/lemonade`]: { H: { offer: false } } },
      },
      { readings: [], policies: {} },
    ],
  },
  {
    name: 'a contested alias keeps the downloaded incumbent',
    rows: [],
    steps: [
      { readings: [{ provider: pc, reading: reading([model('Shared')]) }], policies: {} },
      {
        readings: [
          { provider: pc, reading: reading([model('Shared'), model('Other')]) },
          { provider: provider(MAC, 'ollama', 'http://mac.lan:11434'), reading: reading([model('shared')]) },
        ],
        policies: { [`${PC}/lemonade`]: { Other: { alias: 'shared' } } },
      },
    ],
  },
]

const fromRoute = (id: string, r: any): Row => {
  const { input_cost_per_token: _i, output_cost_per_token: _o, ...info } = r.model_info
  return {
    id,
    dbModel: true,
    modelName: r.model_name,
    upstream: r.litellm_params.model,
    apiBase: r.litellm_params.api_base,
    timeout: r.litellm_params.timeout ?? null,
    modelInfo: { max_input_tokens: 4096, max_output_tokens: 4096, ...info, id, db_model: true },
    tag: { ...r.model_info.daedalus, rev: r.model_info.daedalus.rev ?? null },
  }
}

const out: unknown[] = []
for (const s of scenarios) {
  const rows: Row[] = structuredClone(s.rows)
  let n = 0
  const steps: unknown[] = []
  for (const [i, step] of s.steps.entries()) {
    const log: string[] = []
    if (step.age) {
      const row = rows[step.age.row] as Row
      if (step.age.to === 'static') row.dbModel = false
      else if (row.tag) row.tag = { ...row.tag, rev: null }
    }
    const gw = {
      info: async () => structuredClone(rows),
      add: async (r: any) => {
        if (step.fault === 'refuse') throw new Error('refused')
        if (step.fault === 'noop') return
        rows.push(fromRoute(`db${String(++n)}`, r))
        log.push(`add ${r.model_name}`)
        if (step.fault === 'lost') throw new Error('reply lost')
      },
      remove: async (id: string) => {
        const at = rows.findIndex((x) => x.id === id)
        log.push(`remove ${rows[at]?.modelName ?? id}`)
        if (at >= 0) rows.splice(at, 1)
      },
    }
    let outcome: unknown
    try {
      // biome-ignore lint/suspicious/noExplicitAny: made-up readings carry only the fields the sync reads
      const summary = await reconcile(gw as any, step.readings as any, (p: any) => step.policies[`${p.machine}/${p.kind}`] as any, i + 1)
      outcome = { summary }
    } catch (e) {
      outcome = { error: e instanceof Error ? e.message : String(e) }
    }
    steps.push({ ...step, now: i + 1, log, ...(outcome as object), rows: structuredClone(rows) })
  }
  out.push({ name: s.name, rows: s.rows, steps })
}

const external = (name: string) => ({ model_name: name, model_info: { id: 'shared', db_model: true } })
const managed = {
  model_name: 'mine',
  model_info: { id: 'shared', db_model: true, daedalus: { node: 'pc', kind: 'lemonade', id: 'm' } },
}
const bodies: unknown[] = [
  { data: [external('a'), external('b'), { ...managed, model_info: { ...managed.model_info, id: 'own', daedalus: { ...managed.model_info.daedalus, rev: 'abc' } }, litellm_params: { model: 'openai/m', api_base: 'http://x/v1', timeout: 600 } }] },
  { data: [managed, external('other')] },
  { data: [external('other'), managed] },
  { data: [managed, { ...managed, model_name: 'another' }] },
  { data: [external('same'), external('same')] },
  { data: [{ ...managed, model_info: { id: 'id', daedalus: {} } }] },
  { data: [external('ok'), {}] },
  { data: [external(' ')] },
  { data: [{ ...managed, model_info: { id: '' } }] },
  { nodata: true },
]
const inventory = bodies.map((body) => {
  try {
    return { body, rows: syncInventory(body) }
  } catch (e) {
    return { body, error: e instanceof Error ? e.message : String(e) }
  }
})
process.stdout.write(`${JSON.stringify({ scenarios: out, inventory }, null, 2)}\n`)
TS
