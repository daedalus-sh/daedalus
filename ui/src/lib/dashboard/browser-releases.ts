// The current stable release of each Chromium-based browser, from the
// vendor's own feed, so a node's Chromium tab can say whether the browser
// it has is the one the vendor is shipping. Three feeds are machine-
// readable and answer this box: Google's VersionHistory API, Microsoft's
// Edge update service, and Brave's GitHub releases. Arc publishes no feed
// this box can reach, and Vivaldi and Opera are not asked; those show
// their installed version and stop.
//
// Cached six hours in this process, per (kind, platform). A feed that does
// not answer leaves `latest` null with the reason, and a stale answer is
// kept for the day rather than dropped.

export type BrowserLatest = {
  kind: string
  /** "154.0.8037.58", or null when the feed did not answer. */
  latest: string | null
  /** ISO date the vendor published it, where the feed says. */
  publishedAt: string | null
  source: string
  error: string | null
}
