import type { MailIdentity } from '../../host/contract/domains/site'

// The box's outbound mail relay, read back from what it logged.
//
// A reader two pages share and neither owns: Monitoring › Alerts, because
// every alert path ends at this relay, and Email, because it is how mail
// leaves the box. Each draws its own boards from the one reading: Alerts the
// summary (`loadMailRelay`), Email every delivery as well (`loadRelayLog`).
//
// A dead relay password makes the box QUIETER, not louder: the relay failing
// produces no alert about itself, because the notice would travel the path
// that just broke. Only msmtp's sends are here (OnFailure units, smartd,
// anything using sendmail); Grafana and healthchecks talk SMTP themselves and
// never reach this log. `lastSend` age is a neutral fact — on a healthy box
// alerts are rare, so weeks of silence is normal. Only `failures`, observed
// delivery errors, is bad news.

export type RelayFailure = { agoSeconds: number; unit: string; error: string }

export type MailRelay = {
  /** sender → alertTo and the relay host, from /export/site.json. Null = export missing. */
  identity: MailIdentity | null
  /** Newest successful SMTP handoff, and which unit had news. */
  lastSend: { agoSeconds: number; unit: string; recipients: string | null } | null
  /** Delivery attempts in the window. Null = Loki unreachable, NOT zero. */
  sent30d: number | null
  failed30d: number | null
  /** Newest first, capped — the drill-down behind failed30d. */
  failures: RelayFailure[]
  /**
   * A failure newer than the newest success: the relay may be broken right
   * now. Failures it has since recovered from are history, worth listing but
   * not a headline.
   */
  failing: boolean
}

/** One attempt, as msmtp's syslog line and journald's unit label describe it. */
export type RelayDelivery = {
  /** Milliseconds since the epoch. */
  at: number
  /** The unit msmtp ran inside: whoever had something to say. */
  unit: string
  /**
   * For a `notify-email@<unit>.service` send, the unit whose failure the mail
   * reported (`<unit>`): what the mail was about.
   */
  about: string | null
  recipients: string[]
  /** `mailsize`: the message as handed to the relay. Absent on a failure before DATA. */
  bytes: number | null
  /** The relay's last SMTP reply: `250`, and its text (the provider's queue id rides it). */
  smtpStatus: number | null
  smtpMessage: string | null
  /** sysexits name: EX_OK, EX_TEMPFAIL, EX_NOPERM… */
  exitCode: string
  ok: boolean
  /** msmtp's own diagnosis (`errormsg`), on a failure. */
  error: string | null
}

export type RelayLog = {
  /** Every attempt in the window, newest first. */
  deliveries: RelayDelivery[]
  /** The window held more lines than one read returns: counts are lower bounds. */
  capped: boolean
}

export type DeliveryRead = {
  logState?: 'pending' | 'available' | 'unavailable' | 'disabled' | 'stale'
  logAsOf?: number | null
}
