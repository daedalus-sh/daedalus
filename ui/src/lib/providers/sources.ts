// The models from outside the house: a service or an address, its key kept by
// LiteLLM and never told, and which of its models apps can ask for.

export type SourceKind = 'vercel' | 'openrouter' | 'openai' | 'anthropic' | 'compatible'

/** One model a source has. `mode` is LiteLLM's word for what it does; null when unsaid. */
export type SourceModel = { id: string; name: string; mode: string | null }

export type SourceFound = { base: string | null; models: SourceModel[] }

export type Source = {
  /** Also what every one of its models' names begins with. */
  id: string
  kind: SourceKind
  name: string
  /** Where an address answers; null for a service. */
  base: string | null
  on: boolean
  /** All of its models, those to come included. */
  every: boolean
  /** The models served by name: the source's id for each, and the name apps ask for. */
  chosen: { id: string; name: string }[]
  /** Being removed; it goes once LiteLLM holds nothing of it. */
  leaving: boolean
  /** When its key was given here; null for one LiteLLM already had. */
  keyedAt: number | null
  /** Why LiteLLM does not serve it as asked. */
  problem: string | null
  /** When LiteLLM was last brought to this; null while it has not followed the last change. */
  followedAt: number | null
  /** The keys that may ask for its models; null when LiteLLM did not say. */
  users: { key: string; models: string[] }[] | null
}
