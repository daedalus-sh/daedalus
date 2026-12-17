import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { EMPTY_GAP, type VersionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'
import { type DeliveryRead, loadMailRelay, type MailRelay } from '../../../lib/dashboard/mail-relay'
import { basicAuth, getJson } from '../../../lib/http'
import { monitoringGap } from './gap'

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

type GrafanaRule = {
  name?: string
  state?: string
  annotations?: Record<string, string>
  alerts?: { labels?: Record<string, string> }[]
}

/**
 * Grafana's ruler, not prometheus's.
 *
 * Every alert rule on this box is a Grafana-managed one — nix/modules/monitoring
 * provisions them from files — so prometheus's own /rules endpoint is empty
 * and would report "0 alerts" on a box with thirty.
 */
export async function loadAlerts(ctx: Ctx): Promise<AlertsData> {
  // While the controller fills `monitoring.alerts.grafana` (its services
  // reader, with Grafana's login), Grafana is not read here: each read is
  // what a failed one gives, which the controller's fill replaces.
  const owned = controllerInput('monitoring.alerts.grafana')
  const grafana = <T>(path: string) =>
    owned
      ? Promise.resolve(null)
      : getJson<T>(`http://grafana:3000${path}`, {
          headers: {
            Authorization: basicAuth(ctx.secret('GRAFANA_USER'), ctx.secret('GRAFANA_PASS')),
          },
        })

  const delegated = ctx.prom.controllerMetric === 'alert-mail'
  const [body, stats, contacts, health, mail] = await Promise.all([
    grafana<{ data?: { groups?: { file?: string; name?: string; rules?: GrafanaRule[] }[] } }>(
      '/api/prometheus/grafana/api/v1/rules',
    ),
    grafana<{ dashboards?: number; datasources?: number }>('/api/admin/stats'),
    grafana<unknown[]>('/api/v1/provisioning/contact-points'),
    grafana<{ version?: string }>('/api/health'),
    loadMailRelay(ctx, delegated),
  ])

  const groups = body?.data?.groups ?? []
  // `file` is the folder title in Grafana's ruler response; `name` is the
  // evaluation group inside it. The folder is the useful grouping — it is what
  // the sidebar shows and what the provisioning files are organised by.
  const flat = groups.flatMap((g) =>
    (g.rules ?? []).map((r) => ({ folder: g.file ?? '?', rule: r })),
  )

  const byFolder = new Map<string, number>()
  for (const { folder } of flat) byFolder.set(folder, (byFolder.get(folder) ?? 0) + 1)

  // sameMajor, because Grafana maintains several release lines at once and
  // publishes them interleaved by date: 13.1.3, then 13.0.6, then 12.4.8. A box
  // on 13.x compared against the flat list is told it is behind a 12.x patch,
  // which is not an upgrade in any sense.
  const gap = owned ? EMPTY_GAP : await monitoringGap('grafana', health?.version ?? null)

  return {
    gap,
    rules: body === null ? null : flat.length,
    firing: body === null ? null : flat.filter((r) => r.rule.state === 'firing').length,
    pending: body === null ? null : flat.filter((r) => r.rule.state === 'pending').length,
    active: flat
      .filter((r) => r.rule.state === 'firing' || r.rule.state === 'pending')
      .map(({ folder, rule }) => ({
        name: rule.name ?? '?',
        folder,
        // Severity is a label on the generated alert INSTANCE, not on the rule
        // — an inactive rule has no instances at all, which is why this is
        // only read for the active ones.
        severity: rule.alerts?.[0]?.labels?.severity ?? 'unknown',
        summary: rule.annotations?.summary ?? rule.annotations?.description ?? '',
      })),
    byFolder: [...byFolder]
      .map(([label, value]) => ({ label, value }))
      .sort((a, b) => b.value - a.value),
    grafana: {
      dashboards: stats?.dashboards ?? null,
      datasources: stats?.datasources ?? null,
      version: health?.version ?? null,
    },
    delivery: { contactPoints: contacts?.length ?? null, mail: true },
    ...(delegated ? { logState: 'pending' as const } : {}),
    mail,
    mcp: await mcpServer(),
  }
}

/**
 * The read-only MCP server's pin, or null on a host that runs none (and while
 * the controller fills it: `monitoring.alerts.mcp`).
 */
async function mcpServer(): Promise<AlertsData['mcp']> {
  if (controllerInput('monitoring.alerts.mcp')) return null
  const version = await imageTag('mcp-grafana')
  return version === null ? null : { version, gap: await monitoringGap('mcp-grafana', version) }
}
