// The provider kinds: what a machine on the network can offer the gateway,
// as one interface. A kind knows what its models are called, how one of them
// becomes a LiteLLM route, and where its OpenAI surface hangs. This file is
// the pure half: types and mappings, no network. The readers live in
// host/providers/read.ts; the AI page and the gateway sync both use them,
// and neither knows a provider by anything but its kind and machine.
//
// Two kinds cover every provider on this network today:
// - `lemonade`: Lemonade Server, OpenAI-compatible under /api/v1, a catalog
//   with labels, a health document with what is loaded. Same API and port on
//   every OS it runs on. Read by the machine's own agent and reported
//   through the controller; only the gateway's model requests dial it.
// - `subgen`: the tv stack's faster-whisper, one STT model behind
//   /v1/audio/transcriptions — a container on this box, with no catalog.
//
// Ollama is deliberately NOT a kind. Lemonade's installer brings it along,
// so a kind for it drew every Lemonade machine twice — two rows, two
// catalogs of the same weights under different names — for something the
// operator never chose. `git show 8410e1f` has the mapping if a machine ever
// runs Ollama on its own.

import { LEMONADE_DEFAULT_PORT } from '../../host/controller/generated/constants'

export type ProviderKind = 'lemonade' | 'subgen'

const PROVIDER_KINDS: readonly ProviderKind[] = ['lemonade', 'subgen']

/** Where each kind answers unless a policy names another port: the agent's own for lemonade. */
export const DEFAULT_PORT: Record<ProviderKind, number> = {
  lemonade: LEMONADE_DEFAULT_PORT,
  subgen: 9000,
}

export const PROVIDER_NAME: Record<ProviderKind, string> = {
  lemonade: 'Lemonade Server',
  subgen: 'subgen (faster-whisper)',
}

/**
 * The kinds a NODE can offer, and so the rows Settings › Machines draws for
 * one. `subgen` is left out on purpose: it is a container on this box, not
 * something a machine on the network runs, and the box contributes it from
 * its own module list (host/providers/fleet.ts). Adding a kind to this list
 * is what puts it on the page and into a node's policy.
 */
export const NODE_PROVIDER_KINDS: readonly ProviderKind[] = ['lemonade']

export function isProviderKind(v: unknown): v is ProviderKind {
  return typeof v === 'string' && (PROVIDER_KINDS as readonly string[]).includes(v)
}

/** LiteLLM's `model_info.mode` vocabulary, the subset providers here can fill. */
export type ModelMode =
  | 'chat'
  | 'embedding'
  | 'rerank'
  | 'audio_transcription'
  | 'audio_speech'
  | 'image_generation'
  | 'image_edit'
  | 'decisions'

export type ProviderModel = {
  /** The id the provider serves it under. */
  id: string
  /** The provider's own labels, kept for the page. */
  labels: string[]
  mode: ModelMode
  supportsTools: boolean
  supportsVision: boolean
  /** On disk at the provider; a catalog entry that is not is not offerable. */
  downloaded: boolean
  sizeGb: number | null
  /** The provider's recipe/backend word, when it has one. */
  recipe: string | null
}

/* ── what a node's agent reads from its provider ──────────────────────── */

// A node's provider is read by the node's own agent, on loopback, and
// reaches this box as the providers document the controller keeps
// (agent/src/node/providers/; `nodes.providers`). The agent carries the
// provider's own words — labels, not modes — and host/controller/wire.ts
// turns them into the shapes below; nothing here dials a provider.

/**
 * What a Lemonade is busy fetching. Present only while a download runs, so
 * an empty list is the resting state rather than a failed read.
 */
export type ProviderDownload = { model: string; percent: number | null; status: string }

/**
 * An inference runtime installed at the provider, with the build serving it.
 *
 * Worth reading separately from the models: the build number is what
 * changes how fast a model runs, and it moves far more often than a
 * Lemonade release does.
 */
export type ProviderBackend = {
  recipe: string
  backend: string
  version: string | null
  url: string | null
}

/**
 * What one model has done at its provider, from the provider's own
 * `/metrics` as the agent read it. These are the running process's gauges,
 * so a provider restart resets them: nothing here is "today" or "since".
 *
 * Null rather than zero for a figure the provider never emitted: zero is a
 * claim that it ran and produced nothing. `tps` and `ttftMs` are the LAST
 * generation, not an average — the provider reports them as gauges — which
 * is exactly the figure that decides between two chat models on disk.
 */
export type ModelFigures = {
  requests: number | null
  inputTokens: number | null
  outputTokens: number | null
  tps: number | null
  ttftMs: number | null
  /** The compute backend that served it, when the provider labelled it. */
  device: string | null
  /** The weights behind the name: `unsloth/gemma-4-12b-it-GGUF:Q4_K_M`. */
  checkpoint: string | null
}

/* ── subgen ───────────────────────────────────────────────────────────── */

/* ── the route a model becomes ────────────────────────────────────────── */
