import { controllerFills, controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { registeredApps } from '../../../host/registered-apps'
import { basicAuth } from '../../../lib/http'

// The services that send through the relay's account with an SMTP client of
// their own, so their mail never passes msmtp: what each one's own log or API
// says it sent. Each reading is there only when the service is. The log
// counts are the controller's (`communications.relay.loki`,
// agent/queries/src/loki/relay.rs); this file reads the rest.
//
//   healthchecks  `sendalerts` prints one line per notification it tries:
//                 `  <channel> (email) OK in 2.2s`, or `… Error in 2.2s: <why>`
//                 (hc/api/management/commands/sendalerts.py), so both counts
//                 are real.
//   Grafana       logs a failed delivery (`Notify for alerts failed`, with
//                 `email` in its error) and nothing for a delivered one, so
//                 its count is of failures; its email contact points come
//                 from the provisioning API.
//   apps          the per-app `mail.enable` switch: the fact, no count.

export type HealthchecksMail = { sent: number; failed: number }

export type GrafanaFailure = { at: number; error: string }

export type GrafanaMail = {
  /** Email receivers across Grafana's contact points. Null: Grafana did not answer. */
  contactPoints: number | null
  /** Failed email deliveries in the window. Null: Loki did not answer. */
  failed: number | null
  /** The newest failure: when, and Grafana's error. */
  lastFailure: GrafanaFailure | null
}

export type OwnMailers = {
  healthchecks: HealthchecksMail | null
  grafana: GrafanaMail | null
  /** Apps with the relay switched on, by name. */
  apps: string[]
}

type Reads = Pick<Ctx, 'http' | 'secret' | 'modules'>

async function grafanaMail(ctx: Reads): Promise<GrafanaMail> {
  // The controller counts them once it owns the read
  // (`communications.relay.grafana`).
  const points = controllerInput('communications.relay.grafana')
    ? null
    : await ctx.http.getJson<{ type?: string }[]>(
        'http://grafana:3000/api/v1/provisioning/contact-points',
        {
          headers: {
            Authorization: basicAuth(ctx.secret('GRAFANA_USER'), ctx.secret('GRAFANA_PASS')),
          },
        },
      )
  return {
    contactPoints: points === null ? null : points.filter((p) => p.type === 'email').length,
    failed: null,
    lastFailure: null,
  }
}

export async function loadOwnMailers(ctx: Reads): Promise<OwnMailers> {
  const [grafana, apps] = await Promise.all([
    ctx.modules.enabled('monitoring') ? grafanaMail(ctx) : Promise.resolve(null),
    registeredApps().catch(() => []),
  ])
  return {
    ...controllerFills({ hcEnabled: ctx.modules.enabled('healthchecks') }),
    healthchecks: null,
    grafana,
    apps: apps.filter((a) => a.mail).map((a) => a.name),
  }
}
