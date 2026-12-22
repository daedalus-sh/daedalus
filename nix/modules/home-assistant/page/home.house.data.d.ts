import type { VersionGap } from '@daedalus/ui/lib/dashboard/github'

type Tally = {
  label: string
  value: number
}[]

/** The slice this file answers, for its view. */
export type Data = {
  version: string | null
  gap: VersionGap
  reachable: boolean
  people: {
    name: string
    home: boolean
  }[]
  lightsOn: number
  lightsTotal: number
  switchesOn: number
  entities: number
  automations: {
    total: number
    on: number
  }
  unavailable: number
  unavailableBy: Tally
  domains: Tally
  temperatures: Tally
  place: {
    name: string | null
    country: string | null
    timeZone: string | null
    state: string | null
  }
  integrations: number | null
}
