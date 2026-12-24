import type { EngineLock } from '../../../host/contract/domains/repo'
import type { NixosFacts } from '../../../host/contract/domains/site'
import type { EngineUpdateStatus, ImageUpdateStatus } from '../../../host/update-status'
import type { Workspace } from '../../../host/workspaces'
import type { ServiceGroup } from '../../../lib/dashboard/service-groups'
import type { ContainerRow, ManualRow } from '../../../lib/dashboard/update-rows'
import type { QueueItem } from '../../../lib/update-queue'

export type {
  ContainerRow,
  ManualRow,
  UpdateRow,
} from '../../../lib/dashboard/update-rows'

// Every digest-pinned container on the box, and whether it is behind — then
// every pin that is not a container's own image (fleet.manualPins), with the
// file a bump edits and, for a base the configuration pins, the button.
//
// Dozens of containers — the exporters, the redis and postgres sidecars — have
// no tab and never will: nobody opens a metrics exporter, and a Board about
// node-exporter would say nothing a person wants. What they DO have is a pin
// that ages exactly like Jellyfin's, and this is where that fact appears.
//
// ── it costs no network ───────────────────────────────────────────────────
//
// Everything here is a local read: the pins come from the nix export, the
// verdicts from the registry probe, the running versions from image labels —
// snapshot files, all already cached by their own modules. That is what makes
// a table of every container reasonable to render at all.
//
// The changelogs are NOT here, deliberately. A GitHub release list per
// container on every page load would spend the hourly budget in one visit to
// answer a question about containers nobody asked about. They load per row,
// on expand, from the controller (`updates.changelog`).

export type UpdatesData = {
  rows: ContainerRow[]
  /**
   * The pins that are not a container's own image (fleet.manualPins): local
   * builds' bases, the build tools, a source commit — each with the file a
   * bump edits; a configuration base is `updatable`.
   */
  manual: ManualRow[]
  /**
   * Every row above, by the service it belongs to (lib/dashboard/service-groups):
   * the unit the page draws. Keys are `c:<container>` / `m:<pin id>`.
   */
  groups: ServiceGroup[]
  /** Rows whose verdict is `tag-moved` or `newer-tag`, updatable or not. */
  behind: number
  /** When the registry probe last ran. Null if it never has. */
  checkedAt: string | null
  /** True when the probe's answers are missing entirely, not merely old. */
  probeMissing: boolean
  /**
   * The update's current state, so a page opened mid-update joins the run
   * already in progress rather than offering to start a second one.
   */
  status: ImageUpdateStatus
  /** The pins queued to move together, as the controller's store holds them. */
  queue: QueueItem[]
  /** The engine's own pin — the card above the table. */
  engine: EngineFacts
  /** The NixOS release this generation was built with, from the site export. */
  nixos: NixosFacts
}

// ── the engine itself ─────────────────────────────────────────────────────
//
// The one pin on the page that is not an image: the configuration's
// `daedalus` flake input, locked by rev. Its "registry" is the engine clone
// on the box — the input is `git+file://<clone>?ref=main`, so "latest" is
// that clone's `main` once it has been fast-forwarded from origin — and its
// update is the same shape as an image's: move the pin, build, switch, verify
// that the control plane came back, revert if it did not, push.
//
// Two snapshots answer where things stand, and neither is fetched for it:
// the repo snapshot publishes the lock's node, the workspace snapshot the
// clone's head, its dirtiness and how far it is behind the origin it last
// fetched (every 30 minutes). Either missing is "unknown" — never a guess.

/** Where the pinned engine stands against the clone, and the clone against origin. */
export type EngineVerdict =
  /** The clone's main is what the lock pins, and origin has nothing newer as of the last fetch. */
  | 'current'
  /** Origin has commits the clone has not taken; an update fast-forwards and pins them. */
  | 'behind-origin'
  /** The clone's main is past the lock — commits landed locally and were never pinned. */
  | 'unpinned'
  /** This server follows releases, and a newer one is out (`release`). */
  | 'released'
  /** The lock, the clone, or both are not published; or the release feed was not asked of late. */
  | 'unknown'

export type EngineFacts = {
  /** The lock's `daedalus` node; null until the repo snapshot carries it. */
  pinned: EngineLock | null
  /** The engine's workspace clone; null when none is under the workspace root. */
  clone: Workspace | null
  verdict: EngineVerdict
  /** site.json's `developer.engineOverride` — the update is refused while it is on. */
  override: boolean
  /** What the update goes by (nix `fleet.daedalus.follow`): the newest release, or `main`'s newest commit. */
  follow: 'releases' | 'main'
  /** Following releases: the newer one that is out, by its build and what people call it. */
  release: { tag: string; build: string; release: string | null } | null
  /** Following releases: when the feed was last asked. */
  checkedAt: string | null
  status: EngineUpdateStatus
}
