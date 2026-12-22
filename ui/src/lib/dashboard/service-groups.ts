// Which service each pinned image belongs to — the unit System › Updates
// groups by.
//
// The unit is what gets UPDATED TOGETHER. Immich's server, machine learning,
// postgres and redis are one release; the *arrs, Jellyfin and the tools that
// configure and clean up after them are one sitting, because a Sonarr major
// is also a Recyclarr and a Cleanuparr question. The nix side already names
// most of those sets: `fleet.logStacks` (exported as `/export/switches.json`'s
// `stacks`) maps every multi-container stack to its members, and a container
// missing from it is its own one-member stack. So the grouping is read first —
// a new stack groups itself — and corrected where a set spans stacks:
//
//   - FOLD names a stack that rides another: the *arr helpers into the TV
//     stack. A module may name it itself instead (its manifest's
//     `updates.with`: an MCP sidecar or a vector store into the service it
//     serves), and its group is then titled and drawn by its own `name` and
//     `icon` (`/export/updates.json`'s `groups`) where the tables below are
//     silent.
//   - a pin that is not a container (fleet.manualPins: a local build's base, a
//     build tool) belongs to the service it builds, found through the
//     containers it names; the engine's own pins name the control plane.
//
// Client-safe: pure, so the page can filter and re-sort without a round trip.

export type ServiceGroup = {
  id: string
  label: string
  /** A path under the app's public root, or null for a monogram. */
  icon: string | null
  /** Row keys, `c:<container>` or `m:<manual pin id>`, in the order given. */
  members: string[]
}

export function rowKey(r: { kind: 'container' | 'manual'; container: string }): string {
  return `${r.kind === 'container' ? 'c' : 'm'}:${r.container}`
}
