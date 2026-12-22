/** One record in the zone, as Cloudflare holds it. */
export type ZoneRecord = {
  /** The label under the base domain, or `@` for the apex. */
  short: string
  fqdn: string
  type: string
  content: string
  proxied: boolean
  /** Cloudflare's own note. `Managed by fleet.cloudflareRoutes` for ours. */
  comment: string | null
  /** Age of the last edit, in seconds. */
  changedAgo: number | null
}

/**
 * A published name, and what each side of the front door does with it.
 *
 * `atHome` is pi-hole answering from its own hosts file; `away` is what the
 * zone tells the internet. The pairing is the point — every combination of the
 * two is a different service, and three of the four are intentional.
 */
export type NameRow = {
  short: string
  fqdn: string
  atHome: boolean
  away: 'tunnel' | 'wan' | null
  proxied: boolean
  /** Ours to reconcile: the record carries the route-sync comment. */
  managed: boolean
  changedAgo: number | null
}

/** How one domain is set up to send and receive mail. */
export type MailDomain = {
  domain: string
  mx: string[]
  /** The `all` qualifier decides what a receiver does with a forgery. */
  spf: {
    include: string[]
    qualifier: string | null
  } | null
  /** Selector count — three for Proton, one for SimpleLogin. */
  dkim: number
  dmarc: {
    policy: string | null
  } | null
  /**
   * The records the four readings above were derived FROM.
   *
   * Carried so the summary can be checked rather than trusted. A posture is an
   * interpretation, and an interpretation that hides its inputs is where a
   * page starts claiming DKIM is fine because it counted a record that turned
   * out to be something else.
   */
  records: ZoneRecord[]
}
