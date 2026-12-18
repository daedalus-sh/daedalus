import { controllerFills, controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { moduleSwitches } from '../../../core/site/switches'
import { publishingFacts } from '../../../host/contract/domains/publishing'
import { tunnelOf } from '../../../lib/contract/vpn-egress'
import { feedGap } from '../../../lib/dashboard/feed-gap'
import { EMPTY_GAP, type VersionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'
import { getJson } from '../../../lib/http'
import { nixModulesOf } from '../../../lib/modules/manifest'
import { manifest } from '../manifest'

/* ── Downloads ────────────────────────────────────────────────────────── */

/**
 * The downloaders are one tab because they are one job.
 *
 * The torrent and usenet clients are fed by the same *arrs and land in the
 * same folder; MeTube is the manual case, the thing you point at a URL
 * yourself; a book fetcher fills the shelf. Each has its own version and its
 * own log, which is why they get options on one switch rather than a merged
 * list. The clients a module of the box brings are that module's page (D19),
 * on the same switch, their slices merged into this payload; what is left here
 * is MeTube, an engine module, and the tunnel they share.
 */
export type DownloadsData = {
  metricsState?: 'pending' | 'available' | 'unavailable' | 'disabled'
  metricsAsOf?: number
  /** Which client is on the box: each page adds its own beside MeTube. */
  available: { metube: boolean }
  metube: {
    version: string | null
    gap: VersionGap
    queued: number | null
    pending: number | null
    done: number | null
    /** The most recent finished items, newest last as MeTube stores them. */
    recent: { title: string; status: string }[]
  }
  /**
   * The tunnel every torrent and article goes through.
   *
   * Three facts, not a panel: the tunnel has a page of its own on Network ›
   * Going out, and the only part of it that belongs HERE is the part that
   * silently changes what this tab is reporting. A tunnel that is up but has
   * lost its forwarded port looks perfectly healthy and cannot seed.
   */
  vpn: { up: boolean | null; country: string | null; port: number | null }
}

/**
 * The tunnel the tab's downloaders ride: the one exit whose tenants include a
 * container of a module on the tab that is on. Found, never named — which
 * containers ride which exit is the box's (fleet.vpnEgress).
 */
async function tabTunnel(ctx: Ctx) {
  const spec = manifest.tabs.find((t) => t.id === 'downloaders')
  const on = new Set(spec === undefined ? [] : nixModulesOf(spec))
  const containers = (await moduleSwitches(ctx))
    .filter((m) => on.has(m.id) && ctx.modules.enabled(m.id))
    .flatMap((m) => m.containers)
  if (containers.length === 0) return null
  return tunnelOf((await publishingFacts()).vpnEgress, containers, ctx.hosts.hc)
}

export async function loadDownloads(ctx: Ctx): Promise<DownloadsData> {
  const { hosts } = ctx
  const metube = ctx.modules.enabled('metube')
  const [tunnel, metubeHistory] = await Promise.all([
    tabTunnel(ctx),
    // Through traefik on a scoped bypass (`GET /history`, nix/modules/metube):
    // metube is on traefik-net only, and daedalus is deliberately not. While
    // the controller fills `media.downloaders.metube` (the modules reader),
    // it is not read here: what a failed read gives, which the fill replaces.
    metube && !controllerInput('media.downloaders.metube')
      ? getJson<{
          queue?: { title?: string; status?: string }[]
          pending?: { title?: string }[]
          done?: { title?: string; status?: string }[]
        }>(`${hosts.base('metube')}/history`)
      : null,
  ])
  const [vpnIp, vpnPort] = await Promise.all([
    tunnel ? getJson<{ country?: string }>(`${tunnel.origin}/v1/publicip/ip`) : null,
    tunnel ? getJson<{ port?: number }>(`${tunnel.origin}/v1/portforward`) : null,
  ])

  const metubeVer = metube ? await imageTag('metube') : null
  // The release gap is the controller's feed reader's at `rust`
  // (`media.downloaders.feeds`, lib/dashboard/feed-gap.ts).
  const metubeGap = metube
    ? await feedGap('media.downloaders.feeds', 'alexta69/metube', metubeVer, {
        tag: /^(\d{4}\.\d{2}\.\d{2})$/,
      })
    : EMPTY_GAP
  const done = metubeHistory?.done ?? []

  return {
    available: { metube },
    metube: {
      version: metubeVer,
      gap: metubeGap,
      queued: metubeHistory?.queue?.length ?? null,
      pending: metubeHistory?.pending?.length ?? null,
      done: done.length,
      recent: done
        .slice(-6)
        .reverse()
        .map((d) => ({ title: d.title ?? '?', status: d.status ?? 'finished' })),
    },
    // The tunnel's liveness is the controller's to fill; `metricsJob` is its
    // private join key.
    ...controllerFills({ metricsState: 'pending', metricsJob: tunnel?.job ?? null }),
    vpn: {
      up: null,
      country: vpnIp?.country ?? null,
      port: vpnPort?.port ?? null,
    },
  }
}
