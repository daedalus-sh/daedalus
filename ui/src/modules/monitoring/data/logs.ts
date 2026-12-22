import type { VersionGap } from '../../../lib/dashboard/github'
import type { RunningVersion } from '../../../lib/dashboard/images'

export type LogsData = {
  metricsState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  metricsAsOf?: number
  logState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  logAsOf?: number
  lines1h: number | null
  ingestRate: number | null
  byLevel: {
    label: string
    value: number
  }[]
  volumeHistory: number[]
  errorHistory: number[]
  noisiest: {
    label: string
    value: number
  }[]
  /** Which stack label each line lands under — the coverage question. */
  byStack: {
    label: string
    value: number
  }[]
  /** Containers whose lines land under no registered stack. */
  unregistered: number | null
  /**
   * The write path between journald and Loki, from alloy's scraped metrics.
   *
   * Everything else on this tab is read back OUT of Loki, so all of it goes
   * quiet together when shipping stops — these are the only numbers here that
   * come from prometheus instead and keep talking through that failure.
   * Drops and retries are 24h increases rather than rates because their
   * healthy value is a flat zero and a rate of zero renders indistinguishable
   * from "not measured"; lag is the propagation histogram's 10m mean, which
   * includes journald's own batching (~1s standing is normal, minutes is a
   * backlog).
   */
  ship: {
    lagSeconds: number | null
    /**
     * The journal read rate, the noise-drop stages' rate, and what actually
     * leaves — read minus filtered ≈ sent. Carried together because the gap
     * between read and sent LOOKS like loss and is nix/modules/logging's
     * deliberate drop pipeline; the number that means loss is dropped24h.
     */
    sentPerSec: number | null
    journalPerSec: number | null
    filteredPerSec: number | null
    dropped24h: number | null
    retries24h: number | null
    /** alloy's last config reload — a failed one runs on the OLD rules. */
    configOk: boolean | null
  }
  /**
   * Two versions, because this tab has two subjects.
   *
   * Loki stores and answers; alloy tails journald and ships. They are separate
   * projects on separate release cycles, and the usual failure — lines stop
   * arriving — is as likely to be one as the other. Naming only the store
   * would leave the half that actually touches the journal unversioned.
   */
  loki: {
    version: string | null
    gap: VersionGap
  }
  alloy: {
    running: RunningVersion
    gap: VersionGap
  }
}
