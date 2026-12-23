import type { fetchApp } from '../../server/registry'

export type LoaderData = Awaited<ReturnType<typeof fetchApp>>
export type AppRecord = NonNullable<LoaderData>['app']

/* The prose faces and small shapes the app page's tab bodies share. Spelled
   once here rather than repeated across a dozen files, the way lib/tone.ts spells the
   tone utilities: they are one decision, and a copy that drifts is a tab
   whose captions are a different grey from its neighbour's.

   Whole literal strings, so Tailwind's scanner still sees every utility. */

/** The sentence under a heading, or in place of a panel the app cannot fill. */
export const LEDE = 'mt-1 mb-0 max-w-[74ch] text-ui text-subdued'

/** The one line of prose a stat strip is allowed, directly under the numbers. */
export const STRIP_FOOT = '-mt-7 mb-11 max-w-[74ch] text-ui text-muted-foreground'

/** A title opening a section inside a tab body. */
export const SECTION_HEAD =
  'mt-11 mr-0 mb-3.5 ml-0 flex flex-wrap items-baseline gap-x-2.5 gap-y-1 text-section text-foreground'

/** The muted note beside a section head. */
export const SECTION_HEAD_SMALL = 'text-ui font-normal tracking-normal text-muted-foreground'
