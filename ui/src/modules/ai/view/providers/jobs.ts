import {
  AudioLines,
  Captions,
  Ellipsis,
  EyeOff,
  Image,
  ImagePlus,
  ListFilter,
  type LucideIcon,
  MessagesSquare,
  Mic,
  ScanText,
  Signpost,
  Waypoints,
} from 'lucide-react'
import type { GatewayData } from '../../data/gateway'
import type { ProviderMachine } from '../../data/providers'

// What AI does here, in words: each published name is a job, and a computer or an outside service
// that answers it.

type Kind = { name: string; icon: LucideIcon }
/** The names with a meaning of their own, in the order they are shown. */
const BY_ALIAS: Record<string, Kind> = {
  smart: { name: 'Think and answer', icon: MessagesSquare },
  embeddings: { name: 'Search by meaning', icon: Waypoints },
  reranking: { name: 'Put results in order', icon: ListFilter },
  decision: { name: 'Decide', icon: Signpost },
  ocr: { name: 'Read a picture', icon: ScanText },
  stt: { name: 'Speech to text', icon: Mic },
  tts: { name: 'Text to speech', icon: AudioLines },
  image: { name: 'Draw a picture', icon: Image },
  'image-hq': { name: 'Draw it better', icon: ImagePlus },
  uncensored: { name: 'No filter', icon: EyeOff },
}
const BY_MODE: Record<string, Kind> = {
  chat: { name: 'Think and answer', icon: MessagesSquare },
  embedding: { name: 'Search by meaning', icon: Waypoints },
  rerank: { name: 'Put results in order', icon: ListFilter },
  audio_transcription: { name: 'Speech to text', icon: Mic },
  audio_speech: { name: 'Text to speech', icon: AudioLines },
  image_generation: { name: 'Draw a picture', icon: Image },
}
const OUTSIDE: Record<string, string> = {
  anthropic: 'Anthropic',
  openai: 'OpenAI',
  openrouter: 'OpenRouter',
  vercel_ai_gateway: 'Vercel AI Gateway',
}

const kindOf = (alias: string, mode: string | null): Kind =>
  BY_ALIAS[alias] ?? BY_MODE[mode ?? 'chat'] ?? { name: alias, icon: Ellipsis }

/** `Qwen3.8-27B-Q4_K_M` as a person says it: `Qwen3.8 27B`. */
export const modelName = (id: string): string =>
  (id.split('/').pop() ?? id)
    .replace(/-GGUF$/i, '')
    .replace(/-Q\d\w*$/i, '')
    .replace(/[-_]+/g, ' ')
    .replace(/^[a-z]/, (c) => c.toUpperCase())

export type Job = {
  key: string
  name: string
  icon: LucideIcon
  /** The model that does it. */
  model: string
  title: string
  /** How often it was asked, when the one that answers counts it. */
  asked: number | null
}
export type Answerer = {
  key: string
  name: string
  /** Null for a service outside the house. */
  machine: ProviderMachine | null
  awake: boolean
  jobs: Job[]
}

/** Who answers what: the computers with a job, then what is outside. */
export function answerers(
  machines: ProviderMachine[],
  routes: GatewayData['routing']['routes'],
): Answerer[] {
  const order = Object.keys(BY_ALIAS)
  const rank = (alias: string) => (order.includes(alias) ? order.indexOf(alias) : order.length)
  const here = machines
    .map((m): Answerer => {
      const mine = routes
        .filter((r) => r.daedalus?.node === m.machine && r.daedalus.kind === m.kind)
        .sort((a, b) => rank(a.alias) - rank(b.alias) || a.alias.localeCompare(b.alias))
      const jobs = mine.map((r) => {
        const id = r.daedalus?.id ?? r.upstream
        const k = kindOf(r.alias, r.mode)
        return {
          key: r.alias,
          name: k.name,
          icon: k.icon,
          model: modelName(id),
          title: `${r.alias}: ${id}`,
          asked: m.models.find((x) => x.id === id)?.figures?.requests ?? null,
        }
      })
      // A model that answers without going through the gateway.
      const own = m.models
        .filter((x) => x.loaded !== null && !mine.some((r) => r.daedalus?.id === x.id))
        .map((x) => {
          const k =
            m.kind === 'subgen'
              ? { name: 'Write subtitles', icon: Captions }
              : kindOf(x.alias, x.mode)
          return {
            key: `own:${x.id}`,
            name: k.name,
            icon: k.icon,
            model: modelName(x.id),
            title: x.id,
            asked: x.figures?.requests ?? null,
          }
        })
      return {
        key: m.id,
        name: m.machine === 'box' ? 'Server' : m.name,
        machine: m,
        awake: m.reachable,
        jobs: [...jobs, ...own],
      }
    })
    .filter((a) => a.jobs.length > 0)
  const outside = new Map<string, number>()
  for (const r of routes) {
    if (r.daedalus !== null) continue
    const who = r.upstream.split('/')[0] ?? r.upstream
    outside.set(who, (outside.get(who) ?? 0) + 1)
  }
  return [
    ...here,
    ...[...outside].map(([who, n]) => ({
      key: `out:${who}`,
      name: OUTSIDE[who] ?? who,
      machine: null,
      awake: true,
      jobs: [
        {
          key: `out:${who}`,
          name: 'Anything else',
          icon: Ellipsis,
          model: n === 1 ? '1 model' : `${String(n)} models`,
          title: 'Asked for by its full name',
          asked: null,
        },
      ],
    })),
  ]
}
