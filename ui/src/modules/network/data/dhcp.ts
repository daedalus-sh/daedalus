/**
 * One thing on the LAN: pi-hole's network table and the declared reservations,
 * merged on the hardware address (see `loadDevices`). A device only in the
 * first got whatever was free; one only in the second is declared and has not
 * been switched on.
 */
export type Device = {
  name: string | null
  ip: string
  mac: string
  queries: number
  /**
   * Ages in seconds, resolved on the server rather than timestamps resolved in
   * the browser: the page is streamed, so a clock read on the client would
   * differ from the one the server rendered and hydration would fault.
   *
   * Null for a reservation the resolver has never seen answer.
   */
  lastSeenAgo: number | null
  knownForDays: number | null
  /** Given a fixed address by a declared reservation, rather than whatever the pool had free. */
  reserved: boolean
}

/**
 * pi-hole's DHCP server: the addresses on the LAN are decided here rather than
 * by the router, and the fixed ones are declared in the configuration repo, not
 * clicked into the admin. A reservation is the reason something else on this
 * box is allowed to name an address.
 */
type Dhcp = {
  active: boolean
  router: string
  /** The pool handed out to everything without a reservation. */
  start: string
  end: string
  leaseTime: string
  reservations: {
    mac: string
    ip: string
    name: string
  }[]
  /**
   * False when the hostsfile could not be read — an empty list then means
   * "couldn't ask", not "none declared", and the page says so instead of
   * quietly rendering zero reservations.
   */
  reservationsKnown: boolean
  /** Offers, acks, declines and NAKs since FTL started, from `/api/info/metrics`. */
  counters: {
    offers: number | null
    acks: number | null
    declines: number | null
    nak: number | null
  }
}

/**
 * The DHCP tab. Its own tab rather than a corner of the resolver's (the
 * manifest says why), and loaded on its own rather than out of
 * `loadResolver`, so it costs the metrics call and the device table it
 * actually reads instead of the resolver's eight endpoints.
 */
export type DhcpData = {
  dhcp: Dhcp
  devices: Device[]
  /** pi-hole's version — the same process serves DNS and DHCP. */
  version: string | null
  /** See `piholeAdmin`. */
  admin: string | null
}
