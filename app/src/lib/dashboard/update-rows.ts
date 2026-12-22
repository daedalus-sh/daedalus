import type { PinnedIn } from '../../host/contract/domains/images'
import type { CommitGap, VersionGap } from './github'
import type { ImageFreshness, RunningVersion } from './images'

// One pin as an update decision: what runs, what the registry has, and — for
// a container's digest pin — what the button would move it to.
//
// System › Updates draws every pin on the box from this; a service tab draws
// the few containers it fronts from the same rows, so a verdict never reads
// one way on the fleet page and another on the service's own.
//
// Two kinds of row. A CONTAINER row is a `:tag@sha256:` pin the Update button
// rewrites. A MANUAL row is a pin that is not a container's own image
// (fleet.manualPins: a local build's base, a build tool, a source commit) —
// the same verdict where a registry can give one, and the file a bump edits.
// A manual row whose base the configuration pins is `updatable` too: the
// button moves it under the pin's id, through the same agent.
//
// Local reads only — the pins from the nix export, the verdicts from the daily
// registry probe, the running versions from image labels. The changelogs are
// NOT here: the controller reads them per row, on expand (`updates.changelog`),
// because a GitHub release list per pin on every page load would spend the
// hourly budget in one visit.

/** What the registry and the flake, between them, say about one pin. */
export type UpdateVerdict =
  /** The tag moved and the pin did not — a channel pin with a newer image. */
  | 'tag-moved'
  /** The tag is frozen, but a higher tag of the same shape exists. */
  | 'newer-tag'
  /** Pin and tag agree, and nothing higher was published. */
  | 'current'
  /** The probe has not run, went stale, or the registry refused. */
  | 'unknown'

type RowBase = {
  /** The container, or a manual pin's id. */
  container: string
  running: RunningVersion
  freshness: ImageFreshness | null
  verdict: UpdateVerdict
  /** Whether expanding this row would find any notes to show. */
  hasNotes: boolean
}

/** What the Update button needs to move a pin — both kinds of row carry it. */
type UpdatePolicy = {
  /** The tag this row would move to by default. Null when there is none. */
  target: string | null
  /** Same-shape tags, newest first — what the picker offers. */
  candidates: string[]
  updatable: boolean
  lockstep: string[]
  ceremony: string | null
  /** `ceremony` for a move to a new major only (lib/image-ceremony.ts). */
  majorCeremony: string | null
}

/** A container's digest pin — the row with the button. */
export type ContainerRow = RowBase &
  UpdatePolicy & {
    kind: 'container'
    /** `<repo>:<tag>` — the ref the registry was asked about. */
    image: string
    repo: string
    tag: string
    digest: string
  }

/**
 * A pin that is not a container's own image: the row names the file a bump
 * edits, and — when `updatable`, a base the configuration pins — carries the
 * button as well.
 */
export type ManualRow = RowBase &
  UpdatePolicy & {
    kind: 'manual'
    /** `<repo>:<tag>`, or null for a commit or a release number. */
    image: string | null
    /** The image's tag; null for a commit or a release number. */
    tag: string | null
    digest: string | null
    pinnedIn: PinnedIn
    /** Versions that move with this one, as a set. */
    parts: Record<string, string>
    containers: string[]
    note: string | null
  }

export type UpdateRow = ContainerRow | ManualRow

// ── the pins moved by hand ────────────────────────────────────────────────

// ── the expanded row ──────────────────────────────────────────────────────

/**
 * The notes for ONE row, fetched when it is opened. The controller reads
 * them (`updates.changelog`, agent web/feeds); this is the shape it answers.
 *
 * Two shapes, exactly as the Changelog board takes them: a release gap for a
 * project that cuts releases, a commit gap for an image that tracks a branch.
 * Which applies is a property of the project, not a choice — see
 * lib/dashboard/image-repos.ts.
 */
export type UpdateNotes = {
  container: string
  gap: VersionGap | null
  build: CommitGap | null
  /** The repo the notes came from, for the "we read this" line. */
  repo: string | null
  /**
   * Set by the Rust feed reader alone: why this row's GitHub reads went
   * without its read-only grant (agent/edge/src/feed/live/grant.rs).
   */
  anonymous?: string
}
