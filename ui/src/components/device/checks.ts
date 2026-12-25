import type { AllowSwitch, Check } from '../../host/controller/generated'

// What a computer looked at before it lets something run. The sentences are its own agent's.

/** Empty where it needs nothing, and from an agent older than the checks. */
export const checksOf = (x: AllowSwitch): Check[] => (x as Partial<AllowSwitch>).checks ?? []

/** Why this computer cannot do it, and what to do; null when it can. */
export const stops = (x: AllowSwitch): string | null =>
  checksOf(x)
    .flatMap((c) => (c.wrong === null ? [] : [c.wrong]))
    .join(' ') || null

/** Everything looked at, once for the switches that need the same. */
export function needs(switches: AllowSwitch[]): { label: string; checks: Check[] }[] {
  const of = new Map<string, { label: string; checks: Check[] }>()
  for (const x of switches) {
    const checks = checksOf(x)
    const key = JSON.stringify(checks)
    const same = of.get(key)
    if (same !== undefined) same.label += `, ${x.label}`
    else if (checks.length > 0) of.set(key, { label: x.label, checks })
  }
  return [...of.values()]
}
