import type { Ctx } from '../../../core/ctx'
import { EMPTY_GAP, type VersionGap } from '../../../lib/dashboard/github'
import { type DeliveryRead, loadMailRelay, type MailRelay } from '../../../lib/dashboard/mail-relay'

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

/**
 * Grafana's ruler, not prometheus's: every alert rule on this box is a
 * Grafana-managed one. The controller reads the ruler, the stats, the contact
 * points and the version (`monitoring.alerts.grafana`, its services reader with
 * Grafana's login) and fills each field this leaves at its failed-read value;
 * 6.1.6 removed the app's reads and the login.
 */
export async function loadAlerts(ctx: Ctx): Promise<AlertsData> {
  const delegated = ctx.prom.controllerMetric === 'alert-mail'
  const mail = await loadMailRelay(ctx, delegated)
  return {
    // The release gap is the controller's (`monitoring.alerts.grafana`): empty here.
    gap: EMPTY_GAP,
    rules: null,
    firing: null,
    pending: null,
    active: [],
    byFolder: [],
    grafana: { dashboards: null, datasources: null, version: null },
    delivery: { contactPoints: null, mail: true },
    ...(delegated ? { logState: 'pending' as const } : {}),
    mail,
    // The MCP server's pin and gap are the controller's (`monitoring.alerts.mcp`):
    // null here, which its fill replaces.
    mcp: null,
  }
}
