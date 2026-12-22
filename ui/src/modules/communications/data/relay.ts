import type { DeliveryRead, MailRelay, RelayLog } from '../../../lib/dashboard/mail-relay'
import type { OwnMailers } from './senders'

/** One day of the window, the box's local day. */
export type RelayDay = {
  day: string
  sent: number
  failed: number
}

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
    {
      state: DeliveryRead['logState']
      asOf: number | null
    }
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
