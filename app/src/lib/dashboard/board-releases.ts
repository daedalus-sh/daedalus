// The BIOS releases a board's maker has published, so the Motherboard tab
// can say "eight behind" and what each one changed — read from the maker's
// DOWNLOAD host, not its website.
//
// The website is the obvious source and the wrong one: msi.com and
// gigabyte.com sit behind Akamai's bot manager, which answers 403 to this
// box's address whether the caller is curl or a real Chromium, and to
// Anthropic's fetcher too. The download hosts are plain CDNs. MSI's names
// every package by board code and version (`7E02v1H.zip`), answers a HEAD
// for each with the package's date, 404s cleanly past the newest, and the
// first entry in every package is a one-page release note in English. So
// the list is enumerated, the date is the package's, and the note is read
// out of the first sixteen kilobytes of each package with a Range request —
// the firmware image behind it is ten megabytes nobody here needs.
//
// Gigabyte refuses every plain client and names its packages with an
// opaque token, so its list comes from the box's own browser (below);
// Apple ships firmware inside macOS, so the Mac has no list here and
// says so. A vendor that is not recognised gets nothing and
// no error — the tab shows what SMBIOS knows and stops.
//
// Cached in this process: the list for twelve hours, a version's note
// forever (a published note does not change). A failure keeps the last
// good list and says when it was last read.

type BoardRelease = {
  /** As the maker names it: "1.H0" (MSI, matching SMBIOS), "F42c" (Gigabyte). */
  version: string
  /** ISO date, from the package. */
  date: string | null
  /** The English changelog lines, as published; empty when the note was unreadable. */
  notes: string[]
  url: string | null
  sizeBytes: number | null
}

export type BoardReleases = {
  make: 'msi' | 'gigabyte' | 'apple' | null
  /** Where the list came from, for the foot. */
  source: string | null
  /** Newest first. */
  releases: BoardRelease[]
  /** The running version, spelled the way the list spells it — or null when unmatched. */
  running: string | null
  /** How many releases are newer than the running one; null when unmatched. */
  behind: number | null
  checkedAt: string | null
  /** Something the reader worked out that the numbers alone would not say. */
  note: string | null
  error: string | null
}

// ── the note inside the package ──────────────────────────────────────────

// ── the MSI list ─────────────────────────────────────────────────────────

// ── the Gigabyte list, from the box's browser ────────────────────────────
//
// gigabyte.com refuses every plain HTTP client, and its packages carry an
// opaque per-board token in their names, so neither the site nor the
// download host can be read from here. A real browser gets in — the box's
// shotter Chromium with a browser's fingerprint does — so the list is read
// by a box-side job (the host's stacks/shotter, run as the operator) in a
// directory of its own (nix `fleet.daedalus.boardsDir`, mounted at /boards):
// this reader writes the pages it wants to `request.json`, the job reads each
// page and writes `<id>.json`, and this reader draws it. A host without that
// job leaves the request unanswered, and the tab says so.

// ── the public reader ────────────────────────────────────────────────────
