/**
 * The first agent release that reads the box's apply (agent node/update/
 * `PIN_FLOOR`): an apply below it would swing a machine back and forth.
 */
export const AGENT_PIN_FLOOR = [0, 39, 0] as const

/**
 * A release's version as its tag names it, `<major>.<minor>.<patch>` with no
 * leading zero, as three numbers; null otherwise (controller/decisions.rs
 * `release_version`).
 */
export function releaseVersion(s: string): [number, number, number] | null {
  if (s.length > 32) return null
  const m = /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$/.exec(s)
  return m === null ? null : [Number(m[1]), Number(m[2]), Number(m[3])]
}

/** Negative, zero or positive as `a` is older than, the same as or newer than `b`. */
export function compareVersions(
  a: readonly [number, number, number],
  b: readonly [number, number, number],
): number {
  return a[0] - b[0] || a[1] - b[1] || a[2] - b[2]
}
