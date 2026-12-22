import type { GapOptions, ReleaseKind } from './github'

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
