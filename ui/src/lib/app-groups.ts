import type { ServiceVerdict, Verdict } from '../host/controller/generated'
import type { ModuleSwitch } from './module-switch'
import type { ModuleManifest } from './modules/manifest'
import { itemsOf, PLACES, type Place, placeOf, servicesOf } from './places'
import { type Service, serviceKey } from './services'

// The groups of the Apps page, and what each of its services says of itself.

/** The chips: what is the page's `?tab=`, and its name. */
export const GROUPS = [
  { id: 'yours', label: 'Yours' },
  { id: 'media', label: 'Media' },
  { id: 'household', label: 'Household' },
  { id: 'ai', label: 'AI' },
  { id: 'health', label: 'Food and fitness' },
  { id: 'games', label: 'Games' },
  { id: 'messages', label: 'Messages' },
] as const

export type GroupId = (typeof GROUPS)[number]['id']
export const isGroup = (v: unknown): v is GroupId => GROUPS.some((g) => g.id === v)

export type Says = { dot: 'bad' | 'warn' | 'run' | null; says: string }

export type Entry = Service & {
  group: GroupId
  /** Its own address, where it has one and runs. */
  href: string | null
  state: Says | null
}

/** A service that holds only part of its module: the module's trouble may be another's. */
const alone = (s: Service) => s.runs === undefined

export function stateOf(v: ServiceVerdict | undefined): Says | null {
  if (v === undefined || v.status === 'fine') return null
  if (v.status === 'off') return { dot: null, says: 'Off' }
  if (v.status === 'down') return { dot: 'bad', says: 'Down' }
  return { dot: v.status === 'working' ? 'run' : 'warn', says: v.says.replace(/\.$/, '') }
}

export function entriesOf(
  modules: readonly ModuleManifest[],
  switches: readonly ModuleSwitch[],
  verdict: Verdict | null,
  /** The names of what has a newer version. */
  newer: readonly string[],
): Entry[] {
  const sw = new Map(switches.map((m) => [m.id, m]))
  const said = new Map(
    verdict?.services.flatMap((v) => (v.owner.kind === 'module' ? [[v.owner.id, v]] : [])),
  )
  return servicesOf(modules).map((s): Entry => {
    const m = sw.get(s.module)
    const off = s.off || m?.running === false
    const web = alone(s)
      ? m?.web[0]
      : m?.web.find((w) => w.name === (s.web ?? s.id) || s.runs?.includes(w.name))
    const wrong = alone(s) ? stateOf(said.get(s.module)) : null
    const group = placeOf(serviceKey(s.id))[1].id
    return {
      ...s,
      group: isGroup(group) ? group : 'household',
      href: off || web === undefined ? null : `https://${web.hostname}`,
      state: off
        ? { dot: null, says: 'Off' }
        : (wrong ?? (newer.includes(s.name) ? { dot: null, says: 'Update ready' } : null)),
    }
  })
}

/** The groups this server has something in. */
export function groupsOf(modules: readonly ModuleManifest[]) {
  const apps = PLACES.find((p) => p.id === 'apps') as Place
  const has = new Set(
    itemsOf(apps, modules)
      .filter((x) => x.pages.length > 1)
      .map((x) => x.item.id),
  )
  return GROUPS.filter((g) => g.id === 'yours' || has.has(g.id))
}
