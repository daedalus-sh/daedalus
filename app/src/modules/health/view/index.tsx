import { defineViews } from '../../../lib/modules/tabs'
import type { Tabs } from '../data'
import { manifest } from '../manifest'
import { NutritionView } from './nutrition'
import { TrainingView } from './training'

// The Health pages — a person's record, then what feeds it.
//
// The rule on the tab row separates applications with a page of their own from
// tool servers that exist only behind the gateway. See ../manifest.ts.

// Pantry is drawn by its module's own page (nix/modules/grocy/page/, D19), and
// so is the record (its module's, on a box that runs it).
export const views = defineViews<typeof manifest, Tabs, 'pantry' | 'record'>(
  manifest,
  { nutrition: NutritionView, training: TrainingView },
  ['pantry', 'record'],
)
