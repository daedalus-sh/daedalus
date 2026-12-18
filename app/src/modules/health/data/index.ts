// The Health module's data half: a person's record and the services that feed
// it, a tab per subject. The tab order is ../manifest.ts's; Pantry's loader is
// ./pantry.ts. The record, and the tool servers' tabs, are fed by their
// modules' own pages (D19).

import { defineLoader, type TabPayload } from '../../../lib/modules/tabs'
import { manifest } from '../manifest'
import { loadPantry, type PantryData } from './pantry'

export type Tabs = {
  record: object
  pantry: PantryData
}
export type HealthData = TabPayload<typeof manifest, Tabs>

export const load = defineLoader<typeof manifest, Tabs, 'record'>(
  manifest,
  { pantry: loadPantry },
  ['record'],
)
