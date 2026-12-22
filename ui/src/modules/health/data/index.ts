import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { PantryData } from './pantry'

export type Tabs = {
  record: object
  pantry: PantryData
}

export type HealthData = TabPayload<typeof manifest, Tabs>
