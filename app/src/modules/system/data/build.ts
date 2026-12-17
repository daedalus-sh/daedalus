import { type Hardware, hostFacts } from '../../../lib/dashboard/host-facts'

/* ── Build ────────────────────────────────────────────────────────────── */

/**
 * The parts this machine is made of, and what each of them is doing — "what
 * is it" rather than "how is it behaving" (the manifest says why).
 *
 * Half declared, half measured, and the split is deliberate. What a part IS —
 * its name, its rating, its photograph — cannot be read from the machine: no
 * interface reports that the cooler is an NH-L9x65 or the PSU is 650 W, so
 * those are written down in the view. What a part is DOING is never written
 * down: every temperature, every rpm and every watt on this page is live.
 */
export type BuildData = {
  metricsState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  metricsAsOf?: number
  hardware: Hardware
  /** Board sensors, named by the chip's own labels rather than by `temp3`. */
  temps: { label: string; value: number }[]
  /**
   * Every fan header, including the ones reading zero.
   *
   * The zeros are the point: eight headers with one spinning is a fact about
   * how the machine is wired, and dropping the empty ones would make an
   * unplugged case fan look identical to a header that does not exist.
   */
  fans: { label: string; rpm: number }[]
  /** The rails, for the PSU panel — the only thing on this box that observes it. */
  volts: { label: string; value: number }[]
  /** The iGPU, which does have an exporter. */
  gpu: {
    powerWatts: number | null
    packageWatts: number | null
    frequencyMhz: number | null
    clients: number | null
    busiestEngine: { name: string; pct: number } | null
  }
  cpu: { tempC: number | null; usagePct: number | null; frequencyMhz: number | null }
}

export async function loadBuild(): Promise<BuildData> {
  // Every reading (sensors, the gpu, the cpu) is the controller's to fill
  // (`system.build.metrics`); the parts list is declared.
  const { hardware } = await hostFacts()
  return {
    hardware,
    metricsState: 'pending',
    temps: [],
    fans: [],
    volts: [],
    gpu: {
      powerWatts: null,
      packageWatts: null,
      frequencyMhz: null,
      clients: null,
      busiestEngine: null,
    },
    cpu: { tempC: null, usagePct: null, frequencyMhz: null },
  }
}
