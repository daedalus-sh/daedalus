import type { Ctx } from '../../../core/ctx'
import { networkFacts } from '../../../host/contract/domains/network'
import { publishingFacts } from '../../../host/contract/domains/publishing'
import { classifyRecords, recentlyChanged, type ZoneRecord, zoneDrift } from '../../../lib/dns-zone'
import type { ZoneData } from './dns'
import { unanswered } from './dns-registration'
import { lanIp } from './shared'

// Network › DNS, the zone: the base domain as Cloudflare holds it, sorted into
// what points home, what is mail, what is elsewhere and what is debris, and
// checked against pi-hole and traefik. The controller reads Cloudflare, the
// registry and traefik's router tables and fills each field this leaves at its
// failed-read value (`network.dns.zone`, `.records`, `.dnssec`, `.served`,
// `.registration`; agent/src/service/web/daily/inputs/cloudflare/zone.rs):
// 6.1.6 removed the app's own reads. The rules stay pure in lib/dns-zone.ts.

export async function loadZone(ctx: Ctx) {
  const domain = ctx.site.baseDomain
  const [registration, lan, published, box] = await Promise.all([
    unanswered(),
    networkFacts().then((n) => n.lanHosts),
    publishingFacts(),
    lanIp(),
  ])
  // No record and no router table: the controller fills both.
  const records: ZoneRecord[] = []
  const served = null as Set<string> | null
  const lanSet = new Set(lan.map((h) => h.host))
  const publishedSet = new Set(Object.values(published.webApps).map((w) => w.hostname))

  const { tunnel, wan, names, mail, elsewhere, leftovers, unclassified } = classifyRecords(
    records,
    lanSet,
  )

  const data: ZoneData = {
    domain,
    registration,
    cf: { status: null, plan: null, dnssec: null, createdAgo: null, records: null },
    names,
    elsewhere,
    leftovers,
    mail,
    unclassified,
    tally: {
      total: null,
      house: names.length,
      mail: mail.reduce((n, m) => n + m.records.length, 0),
      elsewhere: elsewhere.length,
      leftovers: leftovers.length,
      unclassified: unclassified.length,
    },
    changed: recentlyChanged(records),
    lanOnly: [...lanSet].filter((h) => !tunnel.has(h) && !wan.has(h)).length,
    drift: zoneDrift({
      published: publishedSet,
      lan,
      lanSet,
      served,
      tunnel,
      box,
    }),
    note: 'Cloudflare did not answer for this zone.',
  }
  return { zone: data, lanNames: lan, box, served }
}
