import { defineViews } from '../../../lib/modules/tabs'
import type { Tabs } from '../data'
import { manifest } from '../manifest'

// The Health pages — a person's record, then what feeds it.
//
// Pantry is drawn by its module's own page (nix/modules/grocy/page/, D19), and
// so is the record (its module's, on a box that runs it). The tool servers'
// pages come with their modules and have no row here.
export const views = defineViews<typeof manifest, Tabs, 'pantry' | 'record'>(manifest, {}, [
  'pantry',
  'record',
])
