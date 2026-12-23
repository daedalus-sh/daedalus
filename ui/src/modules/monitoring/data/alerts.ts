import type { VersionGap } from '../../../lib/dashboard/github'
import type { DeliveryRead, MailRelay } from '../../../lib/dashboard/mail-relay'

// The Alerts tab: Grafana's ruler (every rule here is Grafana-managed), where
// a firing alert goes, and the mail relay read back out of Loki — the one
// delivery path that cannot alert about its own failure (the reader is
// lib/dashboard/mail-relay.ts, which the Communications page shares).

export type AlertsData = DeliveryRead & {
  rules: number | null
  firing: number | null
  pending: number | null
  /** Every rule currently firing or pending, named — a count sends you hunting. */
  active: { name: string; folder: string; severity: string; summary: string }[]
  /** Every rule, in the order of its file. */
  watches: { name: string; state: string; paused: boolean }[]
  byFolder: { label: string; value: number }[]
  grafana: { dashboards: number | null; datasources: number | null; version: string | null }
  /** Where a firing alert actually goes. */
  delivery: { contactPoints: number | null; mail: boolean }
  /** The relay itself, read back from what it logged. */
  mail: MailRelay
  gap: VersionGap
  /** The read-only MCP server over Grafana, when the host runs one: mcp-grafana. */
  mcp: { version: string | null; gap: VersionGap } | null
}
