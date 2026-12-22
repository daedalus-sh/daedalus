import type { MacNoteSection } from './macos-releases'

// What Apple has shipped since the iOS, iPadOS or watchOS a device is
// running, from the same three Apple pages macos-releases.ts reads:
//
// - support.apple.com/100100: a row is titled "iOS 26.1 and iPadOS 26.1",
//   or names one of the two alone when the other did not get the release
//   ("iPadOS 17.7.9", "iOS 26.5.1"), so each system has its own list.
// - gdmf.apple.com/v2/pmv: the `iOS` set is every device that is not a Mac
//   or a Vision Pro. Watches, Apple TVs and HomePods share it and reuse the
//   same version numbers, so a build counts only when it lists an iPhone or
//   an iPad. It holds the current release of each supported line, no
//   history: an older release has no build here.
// - developer.apple.com's release notes, one set for both systems
//   (ios-ipados-release-notes). Not every minor has a page; a version
//   without one gets its major's.
//
// A watch (a phone's accessory, lib/agent/light.ts) is read the same way:
// its rows of the table are titled "watchOS 27.2.1" alone, its builds are
// the feed's `iOS` set too (the ones listing a `Watch…` model), and its
// notes are their own set (watchos-release-notes).

export type AppleOsRelease = {
  /** As Apple prints it: "26.1", "26.0.1". */
  version: string
  build: string | null
  /** ISO date (YYYY-MM-DD) from the security table; null when unknown. */
  date: string | null
  /** Apple's developer release notes for this version's minor; null when none was found. */
  notesUrl: string | null
  /** Apple's security-content page for the release; null when the table links none. */
  securityUrl: string | null
  /** Distinct CVE ids on the security page; null when not read. */
  cves: number | null
  /** One line for a list row: "23 security fixes", or Apple's own line ("This update has no published CVE entries."), or null. */
  summary: string | null
  notes: MacNoteSection[]
}

/** The systems this reader knows: a phone's, a tablet's, a watch's. */
export type AppleOs = 'ios' | 'ipados' | 'watchos'

export type AppleOsReleases = {
  os: AppleOs
  /** The running version and build, as the device reported them. */
  current: { version: string; build: string | null }
  /** The newest version Apple has published for this OS, whatever is running; null when the table did not answer. */
  latest: string | null
  /** How many published releases are newer than `current` (all of them, not just the listed ones). */
  behind: number
  /** The releases newer than `current`, newest first, at most 8, across majors. */
  releases: AppleOsRelease[]
  checkedAt: string
  source: string
  error: string | null
}
