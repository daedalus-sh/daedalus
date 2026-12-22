import type { ModelFigures, ProviderBackend, ProviderDownload } from '../../lib/providers/kinds'
import type { ProviderReport } from '../controller/generated'

/**
 * What the agent found of the install and how it runs — the lifecycle half of
 * its report, carried as it said it (the page and the rail read it; nothing
 * here decides on it). Kept from the last report while the provider is silent.
 */
export type ProviderManaged = Pick<
  ProviderReport,
  'install' | 'pid' | 'session' | 'owner' | 'startup' | 'wanted' | 'lifecycle'
> & { noUserSession: boolean; manualOff: boolean }

// Reading a provider: its catalog, its health and the page's detail.
//
// A NODE's provider is never dialled from here. The node's own agent reads
// it on loopback and pushes what it found up its link; the controller keeps
// the last document and this reads it (`nodes.providers`), so a provider
// answers the box exactly as it answers its own machine, and what the box
// knows about it is as fresh as the agent's last read — a minute, ten
// seconds while a download runs, at once after a residency verb. Only the
// gateway's routes still dial the machine (host/providers/fleet.ts `base`).
//
// The box's own subgen is a container here, reached through the host
// gateway alias, and read directly.
//
// A provider that cannot be read is `reachable: false` with the last catalog
// its machine reported, so a machine asleep keeps its rows on the page and
// its routes in the gateway (host/gateway-sync.ts keeps what belongs to a
// provider that did not answer) — and so does a machine whose agent has not
// reported yet.

/** What the page shows beyond the catalog: downloads, runtimes, per-model figures. */
export type ProviderDetail = {
  downloads: ProviderDownload[]
  backends: ProviderBackend[]
  /** By the provider's model id. Absent means "never served since it started". */
  figures: Record<string, ModelFigures>
}
