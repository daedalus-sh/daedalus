import { bytes, DASH } from '../../../../lib/format'

// What a computer's parts share with the server's own page (components/tokens.ts,
// modules/system/view/shared.tsx): the same words and the same places.

export { CAPTION, EMPTY, MONO, NOTE } from '../../../../components/tokens'

/** Full enough to be in the colour of a fault. */
export const hot = (p: number | null): boolean => p !== null && p >= 90

export function share(used: number | null, total: number | null): number | null {
  return used === null || total === null || total === 0 ? null : (used / total) * 100
}

/** "12.5 GB of 32 GB" */
export function ofTotal(used: number | null, total: number | null): string {
  if (used === null && total === null) return DASH
  return `${used === null ? DASH : bytes(used)} of ${total === null ? DASH : bytes(total)}`
}

/** "iOS" or "iPadOS", as Apple writes the system a light node runs. */
export const lightOsName = (os: string): string => (os === 'ipados' ? 'iPadOS' : 'iOS')
