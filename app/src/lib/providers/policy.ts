import type { ModelMode } from './kinds'

// What the operator says about one provider model: the name the gateway
// exposes it under, whether to expose it at all, and a mode when the
// provider's labels got it wrong. Stored per node in the node's policy
// (`providers.<kind>.models[<id>]`, host/node-policy.ts) and, for this box's own
// provider, under the settings key `providers.box`; read by the gateway sync
// and by the AI page. Pure: the sync and Settings › Machines share it.

export type ModelPolicy = {
  alias?: string
  offer?: boolean
  mode?: ModelMode
}

/** By the provider's model id. */
export type ModelPolicies = Record<string, ModelPolicy>

export const MODEL_MODES: readonly ModelMode[] = [
  'chat',
  'embedding',
  'rerank',
  'audio_transcription',
  'audio_speech',
  'image_generation',
  'image_edit',
  'decisions',
]

export const MODE_WORD: Record<ModelMode, string> = {
  chat: 'chat',
  embedding: 'embeddings',
  rerank: 'reranking',
  audio_transcription: 'speech to text',
  audio_speech: 'text to speech',
  image_generation: 'images',
  image_edit: 'image edits',
  decisions: 'decisions',
}

/** What the gateway accepts as a model name, kept to what a URL and a config file both take. */
const ALIAS_RE = /^[a-z0-9][a-z0-9._-]{0,62}$/

export type ResolvedModel = { alias: string; offer: boolean; mode: ModelMode }

function isModelMode(v: unknown): v is ModelMode {
  return typeof v === 'string' && (MODEL_MODES as readonly string[]).includes(v)
}

/**
 * A policies map from a page or a store, every value checked and every
 * unknown key dropped. Throws with the reason, as the node policy
 * validator does.
 */
export function modelPolicies(v: unknown): ModelPolicies {
  if (typeof v !== 'object' || v === null || Array.isArray(v)) {
    throw new Error('models must be an object keyed by model id')
  }
  const out: ModelPolicies = {}
  for (const [id, raw] of Object.entries(v as Record<string, unknown>)) {
    if (id === '' || id.length > 200) throw new Error('a model id must be 1 to 200 characters')
    if (typeof raw !== 'object' || raw === null) throw new Error(`models.${id} must be an object`)
    const r = raw as Record<string, unknown>
    const p: ModelPolicy = {}
    if (r.alias !== undefined) {
      if (typeof r.alias !== 'string') throw new Error(`models.${id}.alias must be text`)
      const alias = r.alias.trim().toLowerCase()
      if (alias !== '') {
        if (!ALIAS_RE.test(alias)) {
          throw new Error(
            `models.${id}.alias must be letters, digits, dots, dashes or underscores, up to 63 long`,
          )
        }
        p.alias = alias
      }
    }
    if (r.offer !== undefined) {
      if (typeof r.offer !== 'boolean') throw new Error(`models.${id}.offer must be true or false`)
      p.offer = r.offer
    }
    if (r.mode !== undefined) {
      if (!isModelMode(r.mode)) throw new Error(`models.${id}.mode is not a mode the gateway knows`)
      p.mode = r.mode
    }
    if (Object.keys(p).length > 0) out[id] = p
  }
  return out
}

/** The shape stored under the settings key `providers.box` for this box's own provider. */
export type BoxProviderPolicy = {
  subgen?: { offer?: boolean; models?: ModelPolicies }
}
