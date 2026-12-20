// Home › House: Home Assistant, read through its module's declared calls
// (../calls.nix), on the loopback by the reader's host instance. The states
// arrive cut to each entity's id, state, name and device class.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

/** The controller input this slice is: while it fills the house, no call dials. */
export const input = 'home.house.assistant'

type State = { entity_id: string; state: string; attributes?: Record<string, unknown> }
type Config = {
  version?: string
  location_name?: string
  country?: string
  time_zone?: string
  state?: string
  components?: string[]
}
type Tally = { label: string; value: number }[]

const NO_HOUSE = {
  reachable: false,
  people: [] as { name: string; home: boolean }[],
  lightsOn: 0,
  lightsTotal: 0,
  switchesOn: 0,
  entities: 0,
  automations: { total: 0, on: 0 },
  unavailable: 0,
  unavailableBy: [] as Tally,
  domains: [] as Tally,
  temperatures: [] as Tally,
}

function summarise(states: State[] | null): typeof NO_HOUSE {
  if (states === null) return NO_HOUSE

  const domainOf = (id: string) => id.split('.')[0] ?? '?'
  const inDomain = (d: string) => states.filter((s) => domainOf(s.entity_id) === d)
  const attr = (s: State, k: string) => s.attributes?.[k]
  const nameOf = (s: State) => {
    const friendly = attr(s, 'friendly_name')
    return typeof friendly === 'string' ? friendly : (s.entity_id.split('.')[1] ?? s.entity_id)
  }
  const tally = (rows: State[]): Tally => {
    const m = new Map<string, number>()
    for (const s of rows) m.set(domainOf(s.entity_id), (m.get(domainOf(s.entity_id)) ?? 0) + 1)
    return [...m].map(([label, value]) => ({ label, value })).sort((a, b) => b.value - a.value)
  }

  const lights = inDomain('light')
  const automations = inDomain('automation')
  const dead = states.filter((s) => s.state === 'unavailable' || s.state === 'unknown')

  return {
    reachable: true,
    people: inDomain('person').map((s) => ({ name: nameOf(s), home: s.state === 'home' })),
    lightsOn: lights.filter((s) => s.state === 'on').length,
    lightsTotal: lights.length,
    switchesOn: inDomain('switch').filter((s) => s.state === 'on').length,
    entities: states.length,
    automations: {
      total: automations.length,
      on: automations.filter((s) => s.state === 'on').length,
    },
    unavailable: dead.length,
    // Split by domain, the dead count says whether the set has grown
    // somewhere new: some entities here are dead for good.
    unavailableBy: tally(dead).slice(0, 6),
    domains: tally(states).slice(0, 8),
    temperatures: states
      .filter(
        (s) =>
          attr(s, 'device_class') === 'temperature' &&
          Number.isFinite(Number(s.state)) &&
          s.state !== 'unavailable',
      )
      .map((s) => ({ label: nameOf(s), value: Number(s.state) }))
      .slice(0, 6),
  }
}

export async function load(call: ModuleCall, meta: PageMeta) {
  const [states, config] = (await Promise.all([call('states'), call('config')])) as [
    State[] | null,
    Config | null,
  ]
  const version = config?.version ?? null
  return {
    version,
    // Calendar-versioned (`2026.7.4`): the default three-segment tag pattern
    // matches. The controller's fill reads it beside the version
    // (home.house.assistant).
    gap: meta.owned ? meta.emptyGap : await meta.gap('home-assistant', version),
    ...summarise(Array.isArray(states) ? states : null),
    place: {
      name: config?.location_name ?? null,
      country: config?.country ?? null,
      timeZone: config?.time_zone ?? null,
      state: config?.state ?? null,
    },
    // `components` lists integrations and their platforms (`tuya` and
    // `tuya.button` are one integration): counted by integration.
    integrations:
      config?.components === undefined
        ? null
        : new Set(config.components.map((c) => c.split('.')[0])).size,
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
