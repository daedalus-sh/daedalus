/**
 * What switching a role's provider off (or on) would take, said before the
 * switch reaches the draft (Settings › Infrastructure, wave 6.6.4).
 *
 * The facts are the export's (agent/src/service/web/infrastructure.rs): a
 * dependent that blocks without the provider makes the switch refused, never
 * a silent cascade; one that degrades keeps running and loses what its reason
 * says; the provider's own runs and units stop with it. This is a prediction
 * from manifests and provenance, shown apart from what an Apply restarted.
 */
import type { Need, Provider } from '../../server/infrastructure'

export type SwitchPreview = {
  /** Off: what stops. On: what starts. */
  runs: string[]
  units: string[]
  /** Dependents that are on and cannot stay on without it: the switch is refused. */
  blocking: Need[]
  /** Dependents that are on and keep running without it, losing what `reason` says. */
  degrading: Need[]
  refused: boolean
}

export function switchPreview(provider: Provider, on: boolean): SwitchPreview {
  const live = provider.dependents.filter((d) => d.enabled)
  const blocking = on ? [] : live.filter((d) => d.missing === 'block')
  const degrading = on ? [] : live.filter((d) => d.missing !== 'block')
  return {
    runs: provider.impact.runs,
    units: provider.impact.units,
    blocking,
    degrading,
    refused: blocking.length > 0,
  }
}

/** A role's provider row, or null when no module that could fill it is on. */
export function providerOf(
  role: { provider: string | null; candidates: string[] },
  modules: Record<string, Provider>,
): { id: string; provider: Provider } | null {
  const id = role.provider ?? role.candidates[0] ?? null
  if (id === null) return null
  const provider = modules[id]
  return provider === undefined ? null : { id, provider }
}
