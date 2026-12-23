import type { ModelMode } from './kinds'

// What the operator says about one provider model: the name the gateway
// exposes it under, whether to expose it at all, and a mode when the
// provider's labels got it wrong. Stored per node in the node's policy
// (`providers.<kind>.models[<id>]`, host/node-policy.ts) and, for this box's own
// provider, under the settings key `providers.box`; read by the gateway sync
// and by the AI page. Pure: the sync and Devices › Add and manage share it.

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

export type ResolvedModel = { alias: string; offer: boolean; mode: ModelMode }

/** The shape stored under the settings key `providers.box` for this box's own provider. */
export type BoxProviderPolicy = {
  subgen?: { offer?: boolean; models?: ModelPolicies }
}
