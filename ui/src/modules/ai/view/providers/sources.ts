import type { DotState } from '../../../../components/viz'
import { num } from '../../../../lib/format'
import type { Source, SourceKind, SourceModel } from '../../../../lib/providers/sources'

// What the pages say of a source outside the house, and the list its models are chosen from.

type KindInfo = {
  kind: SourceKind
  name: string
  what: string
  /** What every one of its models is called by first; an address gets its own. */
  id: string | null
  /** Where a key of it is made. */
  keys: { href: string; at: string } | null
}
export const KINDS: readonly KindInfo[] = [
  {
    kind: 'vercel',
    name: 'Vercel AI Gateway',
    what: 'One key for the models of many companies',
    id: 'vercel_ai_gateway',
    keys: {
      href: 'https://vercel.com/d?to=%2F%5Bteam%5D%2F%7E%2Fai-gateway%2Fapi-keys%3FshowCreateKeyModal',
      at: 'vercel.com',
    },
  },
  {
    kind: 'openrouter',
    name: 'OpenRouter',
    what: 'One key for the models of many companies',
    id: 'openrouter',
    keys: { href: 'https://openrouter.ai/settings/keys', at: 'openrouter.ai' },
  },
  {
    kind: 'openai',
    name: 'OpenAI',
    what: 'The GPT models',
    id: 'openai',
    keys: { href: 'https://platform.openai.com/api-keys', at: 'platform.openai.com' },
  },
  {
    kind: 'anthropic',
    name: 'Anthropic',
    what: 'The Claude models',
    id: 'anthropic',
    keys: { href: 'https://platform.claude.com/settings/keys', at: 'platform.claude.com' },
  },
  {
    kind: 'compatible',
    name: 'Another address',
    what: 'Anything that answers the way OpenAI does',
    id: null,
    keys: null,
  },
]
export const infoOf = (kind: SourceKind): KindInfo =>
  KINDS.find((k) => k.kind === kind) ?? (KINDS.at(-1) as KindInfo)

/** What a model's first word says, where no source of that name is known. */
export const nameOfPrefix = (id: string): string => KINDS.find((k) => k.id === id)?.name ?? id
export const kindOfPrefix = (id: string): SourceKind | null =>
  KINDS.find((k) => k.id === id)?.kind ?? null

/** LiteLLM has not been brought to what was asked last. */
export const isSettling = (s: Source): boolean => s.leaving || s.followedAt === null

/** How it is, in a word and its dot. */
export function stateOf(s: Source): { dot: DotState; says: string } {
  if (s.leaving) return { dot: 'run', says: 'Being removed' }
  if (s.problem !== null) return { dot: 'bad', says: 'Something is wrong' }
  if (s.followedAt === null)
    return { dot: 'run', says: s.on ? 'Getting ready' : 'Being turned off' }
  return s.on ? { dot: 'ok', says: 'Answers' } : { dot: 'off', says: 'Turned off' }
}

/** Which of its models: "All of its models", "gpt-6-luna", "4 models". */
export function modelsOf(s: Pick<Source, 'every' | 'chosen'>): string {
  if (s.every) return 'All of its models'
  const [one, ...more] = s.chosen
  if (one === undefined) return 'None of its models'
  return more.length === 0 ? (one.id.split('/').pop() ?? one.id) : `${num(more.length + 1)} models`
}

/** What stops when it does, for who is about to press. Null when nobody would notice. */
export function costOf(s: Source, called: (key: string) => string): string | null {
  if (!s.on || s.leaving) return null
  if (s.users === null)
    return 'LiteLLM did not say who uses it. Anything that does will get no answer.'
  const who = [...new Set(s.users.map((u) => called(u.key)))]
  const last = who.pop()
  if (last === undefined) return null
  return who.length === 0
    ? `${last} uses it, and will get no answer from its models.`
    : `${who.join(', ')} and ${last} use it, and will get no answer from its models.`
}

/** Its own id for a model an app asks for by `name`; null when that is none of its. */
function modelOf(s: Source, name: string): string | null {
  const named = s.chosen.find((c) => c.name === name)
  if (named !== undefined) return named.id
  return name.startsWith(`${s.id}/`) ? name.slice(s.id.length + 1) : null
}

/** What is chosen when its list opens: what was, and of all its models those that are in use. */
export function chosenNow(s: Source): ReadonlySet<string> {
  const used = s.every ? (s.users ?? []).flatMap((u) => u.models) : []
  const ids = used.map((name) => modelOf(s, name)).filter((id) => id !== null && id !== '*')
  return new Set([...s.chosen.map((c) => c.id), ...(ids as string[])])
}

/** Who asks for a model that is about to go, and for which. */
export function lostBy(
  s: Source,
  to: { every: boolean; chosen: ReadonlySet<string> },
): { key: string; models: string[] }[] {
  if (to.every) return []
  return (s.users ?? [])
    .map((u) => {
      const ids = u.models.map((name) => modelOf(s, name)).filter((id) => id !== null)
      return { key: u.key, models: ids.filter((id) => id !== '*' && !to.chosen.has(id)) }
    })
    .filter((u) => u.models.length > 0)
}

/** The models to choose from: what it has, then the chosen ones it does not name any more. */
export function choices(
  models: readonly SourceModel[],
  chosen: readonly { id: string }[],
): SourceModel[] {
  const has = new Set(models.map((m) => m.id))
  const gone = [...new Set(chosen.map((c) => c.id))].filter((id) => !has.has(id))
  return [...models, ...gone.map((id) => ({ id, name: id, mode: null }))]
}

/** Those with every word of `find`, in any order. */
export function found(models: readonly SourceModel[], find: string): readonly SourceModel[] {
  const words = find.toLowerCase().split(/\s+/).filter(Boolean)
  if (words.length === 0) return models
  return models.filter((m) => {
    const text = `${m.id} ${m.name}`.toLowerCase()
    return words.every((w) => text.includes(w))
  })
}

/** A name to begin with, from an address: `https://models.example.com/v1` is "example". */
export function nameFrom(address: string): string {
  let host: string
  try {
    host = new URL(address.trim()).hostname
  } catch {
    return ''
  }
  if (host === '' || /^[\d.]+$/.test(host) || host.startsWith('[')) return ''
  const parts = host.split('.')
  const word = (parts.length > 1 ? parts.at(-2) : parts[0]) ?? ''
  return word.charAt(0).toUpperCase() + word.slice(1)
}
