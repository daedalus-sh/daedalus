import { defineViews } from '../../../lib/modules/tabs'
import type { Tabs } from '../data'
import { manifest } from '../manifest'
import { FinanceView } from './finance'

// The Home pages — a tab per household subject.
//
// Read the same way as every Media and AI tab: artwork, the name, the version
// running, the verdict on whether that version is current, one sentence saying
// what this thing is FOR, and the link you came to click. Services whose UIs
// look nothing alike become pages read identically.
//
// The rule on the tab row separates what the house shares from what one person
// uses. See the note in ../manifest.ts for why that is the line.

// Every tab but Finance is drawn by its module's own page (D19): Sign-in and
// Tools by nix/modules/pocket-id/page/ and nix/modules/stirling-pdf/page/,
// House, Photos and Files by their modules' pages in the box's config.
export const views = defineViews<
  typeof manifest,
  Tabs,
  'signin' | 'tools' | 'house' | 'photos' | 'files'
>(manifest, { finance: FinanceView }, ['signin', 'tools', 'house', 'photos', 'files'])
