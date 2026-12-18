import { defineViews } from '../../../lib/modules/tabs'
import type { Tabs } from '../data'
import { manifest } from '../manifest'
import { FilesView } from './files'
import { FinanceView } from './finance'
import { HouseView } from './house'
import { PhotosView } from './photos'

// The Home pages — a tab per household subject.
//
// Read the same way as every Media and AI tab: artwork, the name, the version
// running, the verdict on whether that version is current, one sentence saying
// what this thing is FOR, and the link you came to click. Services whose UIs
// look nothing alike become pages read identically.
//
// The rule on the tab row separates what the house shares from what one person
// uses. See the note in ../manifest.ts for why that is the line.

// Sign-in and Tools are drawn by their modules' own pages (D19):
// nix/modules/pocket-id/page/ and nix/modules/stirling-pdf/page/.
export const views = defineViews<typeof manifest, Tabs, 'signin' | 'tools'>(
  manifest,
  { house: HouseView, photos: PhotosView, files: FilesView, finance: FinanceView },
  ['signin', 'tools'],
)
