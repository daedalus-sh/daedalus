// Home › House: Home Assistant. Its states and config are the controller's
// (`home.house.assistant`: the modules reader's host instance, on the
// loopback, through the module's declared calls in ../calls.nix): it fills
// each field this leaves as an unanswered read leaves it, the release gap
// included. 6.1.6 removed the page's reads.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

/** The controller input this slice is. */
export const input = 'home.house.assistant'

type Tally = { label: string; value: number }[]

export async function load(_call: ModuleCall, meta: PageMeta) {
  return {
    version: null as string | null,
    gap: meta.emptyGap,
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
    place: {
      name: null as string | null,
      country: null as string | null,
      timeZone: null as string | null,
      state: null as string | null,
    },
    integrations: null as number | null,
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
