import { literal, obj, str } from '../../../lib/contract/decode'

// /export/images.json — every container's image, from the two ends the flake
// knows about.
//
// `tags` is what tag each container carries, WHATEVER shape it is
// (`10.11.11ubu2404-ls42`, `jvm-stable`, `latest`, `8`). Deciding whether a
// tag names a version is the reader's job; see lib/dashboard/images.ts for the
// pin-vs-label ordering argument.
//
// `pins` is the same containers seen from the other end: not the tag but the
// ref that tag was frozen from, and whether this app may move it. It exists
// because the Updates page has to render EVERY digest-pinned container —
// including the sidecars and exporters that have no page of their own — and
// a page cannot enumerate what nothing publishes.
//
// `manual` is everything else the box runs on a pin (fleet.manualPins in
// nix/platform/export.nix): the bases of the images built on the box, the
// build tools' images, a source commit. Each names the file a bump edits; a
// base pinned in the configuration is also `updatable` — the Update button
// moves it through the same agent, under the pin's id.

const pinnedInShape = obj({
  /** Which repository holds the literal: the engine, or this box's configuration. */
  repo: literal('engine', 'config'),
  /** Relative to that repository's root. */
  path: str,
})

export type PinnedIn = ReturnType<typeof pinnedInShape>
