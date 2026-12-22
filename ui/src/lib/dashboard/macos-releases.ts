// What Apple has shipped since the macOS a Mac is running, for the macOS
// tab: the point releases of its own line it has not taken, and the next
// major waiting past them — each with its date, its build, Apple's own
// release notes and its security content.
//
// Three Apple pages answer this box, none of them an API meant for it:
//
// - support.apple.com/100100, the security-releases table: every macOS
//   release Apple has published, by name and version, with its date and a
//   link to its security content. The one list that is complete — the
//   developer RSS keeps three items and the version feed omits names.
// - gdmf.apple.com/v2/pmv, the version feed Software Update itself reads:
//   version → build, plus which boards each build is for. Signed by Apple's
//   private root, which no system store carries; that root is pinned below
//   rather than verification switched off.
// - developer.apple.com's release notes, which are DocC pages with a JSON
//   twin under /tutorials/data/: the notes for 26.6 (a point release shares
//   its minor's page) as headings and bullet lists this box can render.
//
// Read when the tab opens, cached six hours; a page that does not answer
// leaves its field empty with the reason and the rest of the tab stands.

export type MacNoteSection = {
  /** "Finder", "Messages", "General"… */
  area: string
  /** "Resolved Issues", "Known Issues", "New Features", "Deprecations". */
  kind: string
  items: string[]
}

export type MacRelease = {
  /** As Apple prints it: "26.6.2", "26.7", "27". */
  version: string
  /** "Tahoe", "Golden Gate". */
  name: string
  build: string | null
  /** ISO date, from the security table. */
  date: string | null
  securityUrl: string | null
  /** Distinct CVE ids on the security page; null when not read. */
  cves: number | null
  /** Apple's own line when there is nothing to count. */
  securityNote: string | null
  /** The developer release notes for this version's minor. */
  notesUrl: string | null
  notes: MacNoteSection[]
}

export type MacReleases = {
  /** The running version and build, as the agent reported them; the name is Apple's for that major. */
  running: { version: string; build: string | null; name: string | null }
  /** The running line's newer releases, newest first. */
  line: MacRelease[]
  /** The next major's newest release, when one is out. */
  next: MacRelease | null
  checkedAt: string
  source: string
  error: string | null
}

/* ── the security table ───────────────────────────────────────────────── */

/* ── the version feed ─────────────────────────────────────────────────── */

/* ── release notes ────────────────────────────────────────────────────── */

/* ── the answer ───────────────────────────────────────────────────────── */
