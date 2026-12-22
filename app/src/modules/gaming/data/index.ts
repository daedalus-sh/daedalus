import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { AoeData } from './aoe'
import type { FactorioData } from './factorio'
import type { LeagueData } from './league'
import type { MinecraftData } from './minecraft'

/**
 * One shape per tab. `TabPayload` turns this into a union keyed on `tab`
 * rather than one shape with optional fields, so the Minecraft view cannot
 * read a Factorio number that is not there.
 */
export type Tabs = {
  factorio: FactorioData
  minecraft: MinecraftData
  league: LeagueData
  aoe: AoeData
}

export type GamingData = TabPayload<typeof manifest, Tabs>
