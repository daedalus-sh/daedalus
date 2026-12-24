import { bytes, DASH } from '../../../../lib/format'
import type { Tone } from '../../../../lib/tone'

// What a computer's parts share with the server's own page (components/tokens.ts,
// modules/system/view/shared.tsx): the same words and the same places.

export {
  CAPTION,
  EMPTY,
  FOOT,
  LIST,
  MONO,
  NOTE,
  ROW,
  ROW_MAIN,
  ROW_SIDE,
  SUB,
} from '../../../../components/tokens'

/** A load or fill percentage's tone on a node's gauges. */
export function loadTone(p: number | null): Tone {
  if (p === null) return 'muted'
  if (p >= 90) return 'bad'
  if (p >= 75) return 'warn'
  return 'muted'
}

export function share(used: number | null, total: number | null): number | null {
  return used === null || total === null || total === 0 ? null : (used / total) * 100
}

/** "12.5 GB of 32 GB" */
export function ofTotal(used: number | null, total: number | null): string {
  if (used === null && total === null) return DASH
  return `${used === null ? DASH : bytes(used)} of ${total === null ? DASH : bytes(total)}`
}

/** Hours → "13 h" | "41 days" | "1.2 years". */
export function hours(h: number | null): string {
  if (h === null) return DASH
  if (h < 48) return `${String(h)} h`
  const years = h / 24 / 365
  return years >= 1 ? `${years.toFixed(1)} years` : `${String(Math.round(h / 24))} days`
}

/** "iOS" or "iPadOS", as Apple writes the system a light node runs. */
export const lightOsName = (os: string): string => (os === 'ipados' ? 'iPadOS' : 'iOS')
