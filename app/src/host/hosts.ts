import { publishingFacts } from './contract/domains/publishing'

// Where a dashboard loader dials, and nothing else: two strings' worth of
// addressing, read from the publishing export. Loaders receive it as `ctx.hosts`
// (core/ctx.ts builds the `Ctx` with this).

export type Hosts = {
  /**
   * `https://<hostname>` for a published webApp.
   *
   * A missing webApp is a catalogue bug, not a runtime condition — the
   * manifest carries every published hostname. Falling back to the bare name
   * yields an obviously-broken link rather than a crashed page.
   */
  base: (app: string) => string
  /**
   * The host as containers see it. Reaching the host from a rootless netns is
   * `host.containers.internal` and never the LAN IP, which under pasta refers
   * back to the container itself.
   */
  service: (id: string) => string
  hc: string
}

export async function makeHosts(): Promise<Hosts> {
  const { webApps, services } = await publishingFacts()
  return {
    base: (app: string) => `https://${webApps[app]?.hostname ?? app}`,
    service(id) {
      const target = services?.[id]
      if (
        !target ||
        !/^[a-z0-9][a-z0-9-]*$/.test(target.host) ||
        !Number.isInteger(target.port) ||
        target.port < 1 ||
        target.port > 65535
      )
        throw new Error(`Missing or invalid service dependency: ${id}`)
      return `http://${target.host}:${target.port}`
    },
    hc: 'http://host.containers.internal',
  }
}
