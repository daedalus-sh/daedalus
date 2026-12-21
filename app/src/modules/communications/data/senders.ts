import { controllerFills } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { registeredApps } from '../../../host/registered-apps'

// The services that send through the relay's account with an SMTP client of
// their own, so their mail never passes msmtp: what each one's own log or API
// says it sent. Each reading is there only when the service is. The log
// counts are the controller's (`communications.relay.loki`,
// agent/queries/src/loki/relay.rs), and so is Grafana's contact-point count
// (`communications.relay.grafana`, its services reader with Grafana's login);
// 6.1.6 removed the app's read. This file holds the shapes and the apps.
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

type Reads = Pick<Ctx, 'modules'>

/** Grafana's half, as a failed read leaves it: the controller fills it. */
function grafanaMail(): GrafanaMail {
  return {
    contactPoints: null,
    failed: null,
    lastFailure: null,
  }
}

export async function loadOwnMailers(ctx: Reads): Promise<OwnMailers> {
  const [grafana, apps] = await Promise.all([
    Promise.resolve(ctx.modules.enabled('monitoring') ? grafanaMail() : null),
    registeredApps().catch(() => []),
  ])
  return {
    ...controllerFills({ hcEnabled: ctx.modules.enabled('healthchecks') }),
    healthchecks: null,
    grafana,
    apps: apps.filter((a) => a.mail).map((a) => a.name),
  }
}
