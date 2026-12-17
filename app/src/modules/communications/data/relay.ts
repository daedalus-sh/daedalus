import type { Ctx } from '../../../core/ctx'
import { monitoredJobsList } from '../../../host/contract/domains/jobs'
import {
  type DeliveryRead,
  loadMailRelay,
  type MailRelay,
  RELAY_WINDOW_DAYS,
  type RelayLog,
} from '../../../lib/dashboard/mail-relay'
import { loadOwnMailers, type OwnMailers } from './senders'

// Communications › the relay tab: the account every system mail leaves through, read
// back from msmtp's own log (lib/dashboard/mail-relay.ts, which Monitoring ›
// Alerts shares), its setup as nix exported it, and who else sends with it.

/** One day of the window, the box's local day. */
export type RelayDay = { day: string; sent: number; failed: number }

/** One unit that ran msmtp in the window, and how it went. */
export type RelayCaller = {
  unit: string
  /** For a failure notice, the unit whose failure it reported. */
  about: string | null
  sent: number
  failed: number
  /** Milliseconds since the epoch. */
  lastAt: number
}

/** The mailers that hand msmtp their mail, as nix declared them. */
export type SystemMailers = {
  /** Null: the export does not say. */
  smartd: boolean | null
  zed: boolean | null
  /** The units whose failure mails (fleet.monitoredJobs, `email = true`), sorted. */
  onFailure: string[]
}

export type RelayData = DeliveryRead & {
  senderLogs?: Record<
    'healthchecks' | 'grafana',
    { state: DeliveryRead['logState']; asOf: number | null }
  >
  /** How far back the log goes, in days. */
  windowDays: number
  relay: MailRelay
  /** Every delivery in the window. Null: Loki did not answer. */
  log: RelayLog | null
  days: RelayDay[]
  callers: RelayCaller[]
  system: SystemMailers
  own: OwnMailers
}

export async function loadRelay(ctx: Ctx): Promise<RelayData> {
  // The log half (deliveries, days, callers, the senders' counts) is the
  // controller's to fill (`communications.relay.loki`).
  const [relay, jobs, own] = await Promise.all([
    loadMailRelay(ctx, true),
    monitoredJobsList(),
    loadOwnMailers(ctx),
  ])
  return {
    logState: 'pending' as const,
    windowDays: RELAY_WINDOW_DAYS,
    relay,
    log: null,
    days: [],
    callers: [],
    system: {
      smartd: relay.identity?.notifiers.smartd ?? null,
      zed: relay.identity?.notifiers.zed ?? null,
      onFailure: jobs
        .filter((j) => j.email)
        .map((j) => j.unit)
        .sort(),
    },
    own,
  }
}
