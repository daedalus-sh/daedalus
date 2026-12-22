import type { ControllerData } from './controller'

/* ── Host ─────────────────────────────────────────────────────────────── */

type State = 'available' | 'disabled' | 'unavailable'
export type HostData = {
  metricsState?: 'pending' | { current: State; history: State }
  metricsAsOf?: number
  cpuPct: number | null
  cpuSpark: number[]
  cores: number | null
  load: { m1: number | null; m5: number | null; m15: number | null }
  uptimeSeconds: number | null
  kernel: string | null
  temps: { label: string; value: number }[]
  /**
   * Pressure-stall: the share of the last five minutes in which SOMETHING was
   * waiting on cpu, io or memory.
   *
   * The number load average was always a proxy for, and a better one — load
   * counts runnable tasks, which on a 16-thread box says nothing without
   * knowing what they were waiting for. Everything here is normally zero;
   * these panels exist for the day one of them is not.
   */
  pressure: { cpu: number | null; io: number | null; memory: number | null }
  containers: { total: number | null; down: string[] }
  failedUnits: number | null
  /**
   * The failed units by NAME, from the host snapshot. The count above is
   * prometheus's and refreshes every 60s; this list refreshes with the
   * snapshot (10 min), so the two can briefly disagree after a unit flips.
   */
  failedUnitsList: { unit: string; description: string | null; subState: string | null }[]
  /**
   * Every boot generation on the box.
   *
   * `configurationLimit` bounds the BOOT MENU, not the profile, so the count
   * here is usually larger than the menu's.
   */
  generations: { id: number; date: string; current: boolean }[]
  /** The controller on its socket, or why it did not answer. */
  controller: ControllerData
}
