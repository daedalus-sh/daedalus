import { boxReleases } from '../../host/contract/domains/updates'
import serviceFeeds from '../feeds.json'
import { releaseSources } from '../release-sources'
import feeds from './feeds.json'
import type { GapOptions, ReleaseKind } from './github'
import { imageLabels } from './images'

// Which project's release notes belong to which container.
//
// Every service tab answers this for its own subject, one
// `versionGap('owner/repo', …)` at a time. The Updates page asks about every
// pinned container at once — including the exporters, sidecars and janitors
// that have no tab — so it needs the answers in one table.
//
// ── why this is a table and not a label read ──────────────────────────────
//
// Images publish `org.opencontainers.image.source`, and it is tempting to
// treat that as the answer. It is not, and the failure is the same one
// lib/dashboard/images.ts documents for versions: the label is a claim the
// PUBLISHER made, and for a repackaged image the publisher is not the project.
//
// On this box, today: every linuxserver image points at its own packaging repo
// (`linuxserver/docker-radarr`), whose releases are `-lsNNN` build numbers
// rather than the Radarr versions anyone wants to read; `calibre-web`'s points
// at `linuxserver/docker-baseimage-ubuntu`, inherited from a base image and
// about a different piece of software entirely; `gluetun`'s points at a fork.
// Rendering any of those as "what changed" would be confidently wrong, which
// is worse than the blank it replaced.
//
// So the curated entry wins, the label is the fallback for a container nobody
// has curated, and a container with neither gets no notes rather than a guess.
// The tag deltas and candidate list still render — "there is a newer tag and
// we cannot tell you what is in it" is a real answer.

export type ReleaseSource = {
  repo: string
  opts?: GapOptions
  /**
   * Compare COMMITS on this branch instead of releases.
   *
   * For an image built off a moving branch, where a release list is not merely
   * uninformative but misleading — gluetun's `:latest` is master, which has
   * diverged from the v3.41.x line, so its release notes would advise a
   * downgrade into a known port-forwarding deadlock. See `commitsSince`.
   */
  branch?: string
  /** Not a forge release list: see `ReleaseKind`. */
  kind?: ReleaseKind
}

/**
 * Container → where its release notes live.
 *
 * Keyed by CONTAINER, not by image: `immich` and `immich-machine-learning` are
 * one project and two containers, and every *arr rides one packaging repo.
 * Keying by image would make those separate questions.
 *
 * Every entry that a service tab also uses is the same repo and the same
 * options that tab passes — deliberately, so the Updates row and the service
 * page cannot disagree about what "3 behind" means.
 */
/**
 * The modules' own entries: each `src/modules/<id>/releases.ts` names the
 * containers that module fronts. Found, not listed, like the manifests. What
 * stays in the table below is the containers no tab owns — exporters,
 * sidecars, janitors — until a module claims them.
 */
const MODULE_SOURCES: Record<string, ReleaseSource> = Object.assign(
  {},
  ...Object.values(
    import.meta.glob<Record<string, ReleaseSource>>('../../modules/*/releases.ts', {
      eager: true,
      import: 'releases',
    }),
  ),
)

// Exporters and sidecars without a dedicated service tab.
const RELEASE_SOURCES: Record<string, ReleaseSource> = releaseSources(feeds)

// A manual build dependency can borrow a reviewed binding. An OCI label
// identifies the image publisher's repository, not the versioned dependency.
export function curatedReleaseSource(container: string): ReleaseSource | null {
  return (
    MODULE_SOURCES[container] ?? RELEASE_SOURCES[container] ?? boxSources(true)[container] ?? null
  )
}

/**
 * The bindings the box's own modules declare beside themselves (module.json
 * `updates.releases`): with `containers`, only those that are a pinned
 * container's notes; otherwise every one, services' too. The engine's tables
 * name no stack outside its catalog, so a box's stack brings its own.
 */
export function boxSources(containers = false): Record<string, ReleaseSource> {
  const declared = Object.entries(boxReleases()).filter(
    ([, b]) => !containers || b.container === true,
  )
  return releaseSources(Object.fromEntries(declared))
}

const SERVICE_SOURCES: Record<string, ReleaseSource> = releaseSources(serviceFeeds)

/**
 * A manual pin's explicit upstream, read as the binding registered for it:
 * the one plain binding of that project and branch (identical definitions
 * count as one), which may name where its versions are read. The Rust
 * reader resolves the same way (`catalog::manual_binding`); a project
 * registered no such way keeps its bare release list here.
 */
export function upstreamSource(repo: string, branch: string | null): ReleaseSource {
  const bare: ReleaseSource = branch === null ? { repo } : { repo, branch }
  const plain = [
    ...Object.values(MODULE_SOURCES),
    ...Object.values(RELEASE_SOURCES),
    ...Object.values(SERVICE_SOURCES),
    ...Object.values(boxSources()),
  ].filter(
    (s) =>
      s.repo.toLowerCase() === repo.toLowerCase() &&
      (s.branch ?? null) === branch &&
      Object.keys(s.opts ?? {}).every((k) => k === 'kind'),
  )
  const kinds = new Set(plain.map((s) => s.kind))
  const [kind] = [...kinds]
  if (kinds.size !== 1 || kind === undefined) return bare
  return kind === 'python' || kind === 'tags'
    ? { ...bare, kind, opts: { kind } }
    : { ...bare, kind }
}

/**
 * Where to read this container's notes, or null if nowhere trustworthy.
 *
 * The label fallback is deliberately narrow: only `github.com/<owner>/<repo>`,
 * and only when nothing is curated. A source URL pointing anywhere else is a
 * repo this app has no reader for, and one pointing at a packaging repo is
 * exactly what the curated table exists to override.
 */
export async function releaseSourceFor(container: string): Promise<ReleaseSource | null> {
  const curated = curatedReleaseSource(container)
  if (curated !== null) return curated

  const { source } = await imageLabels(container)
  if (source === null) return null

  const m = /^https?:\/\/github\.com\/([^/]+\/[^/#?]+?)(?:\.git)?\/?$/.exec(source)
  if (m?.[1] === undefined) return null

  // `notesWhenUnknown`, because an uncurated container is one whose running
  // version this app has no reader for either — so the honest panel is "here
  // is what upstream has published, and we cannot say which of it you have".
  return { repo: m[1], opts: { notesWhenUnknown: true } }
}
