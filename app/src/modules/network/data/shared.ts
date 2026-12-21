import { publishingFacts } from '../../../host/contract/domains/publishing'
import { siteIdentity } from '../../../host/contract/domains/site'

/* ── shared ───────────────────────────────────────────────────────────── */

/** How far back the per-day charts on Coming in, Going out and Proxy reach. */
export const DAYS = 14

/**
 * Where pi-hole's own admin is, from the manifest.
 *
 * The hostname is a nix fact; guessing it produces a link that 404s. Callers
 * append paths from the site ROOT, not `/admin/`: this installation (the NixOS
 * service, not the Docker image the docs describe) answers 404 on `/admin/`
 * and 200 on `/settings-dhcp`.
 */
export async function piholeAdmin(): Promise<string | null> {
  const host = (await publishingFacts()).webApps.pihole?.hostname
  return host === undefined ? null : `https://${host}`
}

/**
 * This box, as the LAN addresses it.
 *
 * Nearly every hosts entry points here, so the address is only worth printing
 * when it does NOT — and that comparison needs something to compare against.
 * `fleet.lanIp` from /export/site.json — the same option that generates those
 * entries, so the two cannot drift apart into a page where every row looks
 * interesting.
 */
export async function lanIp(): Promise<string> {
  return (await siteIdentity()).data.lanIp
}

/** The default route — the router — from /export/site.json. Null when unstated. */
export async function gatewayIp(): Promise<string | null> {
  return (await siteIdentity()).data.network.gateway
}
