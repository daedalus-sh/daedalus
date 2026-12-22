// What version a container is actually running.
//
// Two sources, and the order between them is the whole content of this file.
//
// ── the pin ───────────────────────────────────────────────────────────────
//
// `/export/images.json`'s `tags` (host/contract/domains/images.ts) is every
// container's image tag as the flake wrote it. It is the best answer whenever it carries a version, because it is what this box ASKED
// for: it is in git, it is what a rebuild would reproduce, and it is what a
// bump would change.
//
// It is silent for a pin that names a channel rather than a release —
// `:latest`, `jvm-stable`, a bare major. The alternative for those — reading a
// version back out of a startup banner in Loki — only works while the
// container has restarted inside Loki's retention window.
//
// ── the label ─────────────────────────────────────────────────────────────
//
// `org.opencontainers.image.version` is a standard OCI annotation and most
// publishers set it. It is a fact about the artefact on disk, so it needs no
// network, no API on the service and no log retention — which makes it exactly
// the right fallback.
//
// It is a FALLBACK and not the primary on purpose. Some images inherit the
// annotation from their base and report something unrelated: Cleanuparr's says
// `24.04`, which is Ubuntu's, while its tag correctly says 2.10.1. A
// label-first rule would have made that service confidently wrong, which is
// worse than the blank it replaced.
//
// Published by daedalus-image-snapshot (nix/stacks/daedalus/host/image-snapshot.sh)
// because this app cannot run podman — it is a container itself.

/**
 * What a container is running, and how confidently we know it.
 *
 * `source` is not decoration — it is the difference between a number the page
 * can stand behind and one it inferred, and the panels say which. A version
 * from the pin is reproducible from git; a version from a label is a claim the
 * publisher made about an artefact that a re-pull could silently replace.
 */
export type RunningVersion = {
  version: string | null
  source: 'pin' | 'label' | 'config' | 'unknown'
  /** The commit the image was built from, when the publisher recorded one. */
  revision: string | null
}

// ── the registry ──────────────────────────────────────────────────────────
//
// The third source, answering the one question the other two cannot: a pin
// like `:latest@sha256:…` freezes an image forever, and neither the tag (a
// channel name) nor the label (a fact about the FROZEN artefact) can say
// whether the channel has since moved on. Only the registry knows, so a daily
// host oneshot (daedalus-image-freshness) asks it and publishes the answer
// beside labels.json.

/** What the registry said about one container's pin, from the daily probe. */
export type ImageFreshness = {
  /** The tag ref the pin was taken from, e.g. `ghcr.io/schaka/janitorr:jvm-stable`. */
  image: string
  tag: string
  pinnedDigest: string
  /** Where the tag points now. Null when the registry did not answer. */
  remoteDigest: string | null
  /** The tag no longer points at the pinned digest. */
  moved: boolean
  /** When the image the tag NOW points at was built. Fetched only when moved. */
  remoteCreated: string | null
  /**
   * The version the image the tag NOW points at states about itself.
   *
   * The whole content of an update for a CHANNEL pin. Both sides of
   * `latest → latest` are the same string, so the digests are the only
   * difference and "new digest" is all a row can otherwise say — while the
   * truth is `3.13.14 → 3.13.15`, a CPython patch release. For an image whose
   * project publishes no changelog this IS the changelog, which is why the
   * probe spends a request on it (see nix/stacks/daedalus/host/image-freshness.sh).
   *
   * Null unless the tag moved AND the image follows the `<LANG>_VERSION`
   * convention — most do not.
   */
  remoteVersion: string | null
  /**
   * The highest tag of the same shape, when it is above the pinned one.
   *
   * The answer `moved` cannot give. A release pin — `v1.6.0-ls356` — never
   * moves, so `moved: false` is true and useless while the service sits four
   * releases behind; this is the field that says so. Null means the pin is
   * already the highest, or that the tag names a channel and there is no
   * "newer" version of it to name.
   */
  newerTag: string | null
  /**
   * Tags of the same shape, newest first — what the picker offers.
   *
   * Shape-matched rather than newest-wins, which is what keeps a linuxserver
   * `-lsNNN` build from being "updated" to a plain tag, or `-openvino` to the
   * CPU image. The full argument is in the host probe (image-freshness.sh); the important
   * half here is that this is a shortlist to choose from, not a
   * recommendation — crossing a major is a reading of a changelog.
   */
  candidates: string[]
  checkedAt: string
  /** The registry's refusal, verbatim-ish. Non-null means `moved` says nothing. */
  error: string | null
  /**
   * The pin has moved to a different tag since this row was probed.
   *
   * Computed by `reconcileFreshness`, never read from the file. It is the
   * difference between "the registry says your tag has not moved" and "the
   * registry was asked about a tag you are no longer on" — and a panel that
   * states the first when the second is true is the confidently-wrong answer
   * this whole module is organised against.
   */
  stale: boolean
  /**
   * The pin moved to a tag this probe never listed — a new shape, as when
   * `24-slim` became `26.12.1-slim`. Nothing the probe recorded can be
   * measured against it, so the row has no verdict until the next run: the
   * old run's `newerTag` was the top of a list the new tag is not on, and
   * keeping it read "behind" on a pin that had just been updated.
   */
  unplaced: boolean
}
