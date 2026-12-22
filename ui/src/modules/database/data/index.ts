import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { GarageData } from './garage'
import type { PostgresData } from './postgres'

export type Tabs = {
  postgres: PostgresData
  garage: GarageData
}

export type DatabaseData = TabPayload<typeof manifest, Tabs>
