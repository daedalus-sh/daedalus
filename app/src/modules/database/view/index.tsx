import { defineViews } from '../../../lib/modules/tabs'
import type { Tabs } from '../data'
import { manifest } from '../manifest'

// The Data page — a tab per shared store, each opening with a ServiceHead.
// Why it is its own module rather than a System tab: ../manifest.ts.

// Both tabs are drawn by their modules' own pages (D19): Postgres by
// nix/modules/app-db/page/, object storage by nix/modules/garage/page/.
export const views = defineViews<typeof manifest, Tabs, 'postgres' | 'garage'>(manifest, {}, [
  'postgres',
  'garage',
])
