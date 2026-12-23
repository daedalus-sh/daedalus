import type { Tone } from '../../../components/viz'

/** A route that answers, one that does not, and one that could not be read: grey, not down. */
export function tone(ok: boolean | null): Tone | null {
  return ok === null ? null : ok ? 'ok' : 'bad'
}

/** The bar with a tab's switch, above what it switches. */
export const SWITCH_BAR = 'mx-0 mt-0 mb-6 flex flex-wrap items-center gap-3'
