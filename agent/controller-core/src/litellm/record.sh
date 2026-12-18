#!/usr/bin/env bash
# Writes recorded.json: the routes Node's gateway sync chooses
# (host/gateway-sync.ts `planRoutes`) for each case below, run by the real
# TypeScript in a throwaway node:24 with no network. litellm.rs's tests
# replay every case and must choose the same routes and skip the same
# aliases, in the same order.
#
# Every value is made up; the database URL only lets the modules load (no
# connection is made: --network none). Run after `app/node_modules` is installed (or name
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
  -e TZ=UTC -e DATABASE_URL=postgres://nobody@127.0.0.1:1/none docker.io/library/node:24 \
  bash -ec 'cat >/tmp/record.mts; node_modules/.bin/tsx /tmp/record.mts' >"$here/recorded.json" <<'TS'
const { planRoutes } = await import('/w/app/src/host/gateway-sync.ts')

type Policies = Record<string, { alias?: string; offer?: boolean; mode?: string }>
const provider = (machine: string, kind: string, base: string, offered = true) => ({
  machine,
  machineName: machine,
  os: 'linux',
  kind,
  base,
  offered,
  ui: null,
})
const model = (id: string, mode = 'chat', more: Record<string, unknown> = {}) => ({
  id,
  labels: [],
  mode,
  supportsTools: true,
  supportsVision: false,
  downloaded: true,
  sizeGb: null,
  recipe: null,
  ...more,
})
const reading = (models: unknown[], loaded: unknown[] = [], reachable = true) => ({
  reachable,
  health: { loaded },
  models,
})
const held = (
  modelName: string,
  upstream: string,
  apiBase: string | null,
  tag: { node: string; kind: string; id: string } | null,
  modelInfo: Record<string, unknown> = {},
) => ({
  id: `db-${modelName}`,
  dbModel: true,
  modelName,
  upstream,
  apiBase,
  timeout: null,
  modelInfo,
  tag: tag && { ...tag, rev: null },
})

const PC = '0123456789abcdef'
const MAC = 'fedcba9876543210'
const cases: {
  name: string
  readings: { provider: ReturnType<typeof provider>; reading: ReturnType<typeof reading> }[]
  policies: Record<string, Policies>
  existing: ReturnType<typeof held>[]
}[] = [
  {
    name: 'every mode, a loaded context and a trailing slash',
    readings: [
      {
        provider: provider(PC, 'lemonade', 'http://pc.lan:8000/'),
        reading: reading(
          [
            model('Qwen3-30B-A3B-Instruct-2507-GGUF'),
            model('nomic-embed-text-v2-moe-GGUF', 'embedding'),
            model('bge-reranker-v2-m3-GGUF', 'rerank'),
            model('Whisper-Large-v3-Turbo', 'audio_transcription'),
            model('kokoro-v1', 'audio_speech'),
            model('SD-Turbo', 'image_generation'),
            model('Flux-Kontext', 'image_edit'),
            model('SystemOne-Decide', 'decisions'),
            model('Tiny-Chat', 'chat', { supportsTools: false, supportsVision: true }),
          ],
          [
            { id: 'Qwen3-30B-A3B-Instruct-2507-GGUF', maxContext: 65536 },
            { id: 'Tiny-Chat', maxContext: 16000 },
          ],
        ),
      },
    ],
    policies: {},
    existing: [],
  },
  {
    name: 'policies: an alias, a refusal, a mode, and a model not downloaded',
    readings: [
      {
        provider: provider(PC, 'lemonade', 'http://pc.lan:8000'),
        reading: reading([
          model('Gemma-3-12b-it-GGUF'),
          model('Llama-3.2-3B-Instruct-GGUF'),
          model('Phi-4-mini-GGUF', 'chat', { downloaded: false }),
          model('Some-Embedder', 'chat'),
        ]),
      },
    ],
    policies: {
      [`${PC}/lemonade`]: {
        'Gemma-3-12b-it-GGUF': { alias: 'house-chat' },
        'Llama-3.2-3B-Instruct-GGUF': { offer: false },
        'Some-Embedder': { mode: 'embedding' },
      },
    },
    existing: [],
  },
  {
    name: 'two plain names coincide, one named by the operator',
    readings: [
      {
        provider: provider(PC, 'lemonade', 'http://pc.lan:8000'),
        reading: reading([
          model('gemma-4-12b-GGUF'),
          model('gemma-4-12b-MTP-GGUF'),
          model('mistral-7b-GGUF'),
          model('Mistral-7B-it'),
        ]),
      },
    ],
    policies: { [`${PC}/lemonade`]: { 'gemma-4-12b-GGUF': { alias: 'gemma-4-12b' } } },
    existing: [],
  },
  {
    name: 'held routes: a static one, another provider, our own with its context',
    readings: [
      {
        provider: provider(PC, 'lemonade', 'http://pc.lan:8000'),
        reading: reading([
          model('Static-Clash'),
          model('Static-Same'),
          model('Taken-Model'),
          model('Own-Model'),
        ]),
      },
    ],
    policies: {},
    existing: [
      held('static-clash', 'openai/gpt-x', 'https://example.invalid/v1', null),
      held('static-same', 'openai/Static-Same', 'http://pc.lan:8000/api/v1', null),
      held('taken-model', 'openai/Taken-Model', 'http://mac.lan:8000/api/v1', {
        node: MAC,
        kind: 'lemonade',
        id: 'Taken-Model',
      }),
      held(
        'own-model',
        'openai/Own-Model',
        'http://pc.lan:8000/api/v1',
        { node: PC, kind: 'lemonade', id: 'Own-Model' },
        { max_input_tokens: 49152, max_output_tokens: 16384 },
      ),
    ],
  },
  {
    name: 'two providers offer one alias; one is not offered, one asleep',
    readings: [
      {
        provider: provider(PC, 'lemonade', 'http://pc.lan:8000'),
        reading: reading([model('Shared-Model'), model('Only-PC')]),
      },
      {
        provider: provider(MAC, 'ollama', 'http://mac.lan:11434'),
        reading: reading([model('shared-model'), model('Only-Mac')]),
      },
      {
        provider: provider('box', 'subgen', 'http://subgen:9000', false),
        reading: reading([model('whisper', 'audio_transcription')]),
      },
      {
        provider: provider('aaaaaaaaaaaaaaaa', 'lemonade', 'http://sleepy.lan:8000'),
        reading: reading([model('Sleepy')], [], false),
      },
    ],
    policies: {},
    existing: [],
  },
]

const out = cases.map((c) => {
  const { desired, skipped } = planRoutes({
    // biome-ignore lint/suspicious/noExplicitAny: made-up readings carry only the fields the plan reads
    readings: c.readings as any,
    // biome-ignore lint/suspicious/noExplicitAny: as above
    policies: (p) => c.policies[`${p.machine}/${p.kind}`] as any,
    // biome-ignore lint/suspicious/noExplicitAny: as above
    existing: c.existing as any,
  })
  return {
    ...c,
    plan: {
      desired: desired.map((d) => ({
        route: d.route,
        machine: d.provider.machine,
        kind: d.provider.kind,
      })),
      skipped,
    },
  }
})
process.stdout.write(`${JSON.stringify(out, null, 2)}\n`)
TS
