// "Is it worth updating?" — answered from the vendor's own release notes.
//
// Every service the pages front is pinned: the flake names an image digest, or
// a node's provider sits on whatever its machine last installed. Pinning is
// the right default, but it means nothing here is ever "automatically up to
// date" (oci-containers pulls `--pull missing`), so the update decision is a
// deliberate act —
// and the only thing that makes it a decision rather than a coin flip is
// reading what actually changed in between.
//
// So this fetches the releases BETWEEN what is running and what is current,
// inclusive of the running one. The running release answers "what did I last
// get", the ones above it answer "what am I missing", and one panel shows both
// without opening GitHub at all.
//
// ── why there is a cache here ─────────────────────────────────────────────
//
// Unauthenticated GitHub allows 60 requests per hour per IP. A page that asked
// on every render would exhaust that in a couple of minutes of clicking around
// and then show nothing at all — the worst failure mode, since it looks like
// the feature is broken rather than throttled. Release lists also change a
// handful of times a WEEK, so a cache costs nothing in accuracy. The mechanism
// is lib/cache.ts's two-clock contract.

export type ReleaseNote = {
  version: string
  date: string
  url: string
  sections: { name: string; items: string[] }[]
  /** True when the lists were cut — the entry says so rather than lying. */
  truncated: boolean
}

export type VersionGap = {
  /** What is running. Null when the service could not be asked. */
  installed: string | null
  /** The newest published release, whatever is running. */
  latest: string | null
  /** Releases strictly newer than `installed`, oldest first. */
  behind: string[]
  /** `installed` and everything above it, newest first. */
  releases: ReleaseNote[]
  /** Set when GitHub refused — rate limit, mostly. Shown instead of silence. */
  note: string | null
}

/**
 * Where a binding's versions are read, when it is not a forge's release list:
 * python.org's list, a GitHub tag list, or PostgreSQL's own release pages
 * (read by the controller's feed reader: a gap of majors, not of releases).
 */
export type ReleaseKind = 'python' | 'tags' | 'postgres'

export type GapOptions = {
  /** Not a forge release list; see `ReleaseKind`. */
  kind?: 'python' | 'tags'
  /**
   * Tag → version. n8n publishes `n8n@2.33.4`, everyone else `v1.2.3`, and
   * both repos also carry moving tags (`stable`, `beta`) that are not versions
   * at all — a pattern that fails to match is how those get dropped.
   */
  tag?: RegExp
  /**
   * Keep only releases on the running major.
   *
   * n8n publishes a 1.x LTS line alongside 2.x, interleaved by date. Without
   * this, a box on 2.33.2 is told it is "42 releases behind" because the list
   * includes every 1.123.x patch — a number that is both wrong and alarming.
   */
  sameMajor?: boolean
  /**
   * Show the newest releases even when what is RUNNING cannot be named.
   *
   * For an image that is a digest-pinned `:latest` whose software reports no
   * version anywhere — gluetun-exporter is the case. Normally an unknown
   * `installed` means an empty panel, which is correct (nothing can be said to
   * be pending) and useless. This says the other true thing instead: here is
   * what has been published, and no, we cannot tell you which of it you have.
   * The panel is responsible for saying that second part out loud.
   */
  notesWhenUnknown?: boolean
  /**
   * Order by the number in the release NAME, not the tag.
   *
   * For a project whose tags changed scheme mid-stream: Hermes Agent tagged
   * `v2026.9.24` and titled it "Hermes Agent v0.21.5 (v2026.9.24)", then
   * tagged the next one `v0.21.6`, titled "Hermes Agent v0.21.6". The image
   * tag (what is running) is the calendar one; the tags cannot be ordered
   * against each other, but every name carries the engine number.
   *
   * So the name pattern gives every release a comparable version, `tag` is
   * kept only to FIND the running release (its tag, or a name containing the
   * running string), and `installed` is translated to that release's name
   * version. A running tag no release carries cannot be ordered at all, and
   * the gap says so rather than reading "current".
   */
  byName?: RegExp
}

/** One commit, as an image built off a moving branch can be compared to. */
export type Commit = { sha: string; date: string; subject: string; url: string }

export type CommitGap = {
  /** The commit the running image was built from, short. */
  running: string | null
  /** When that build was cut, `YYYY-MM-DD`. */
  builtOn: string | null
  /** Commits on the branch since it, oldest first. */
  behind: Commit[]
  /** Set when GitHub would not answer, or the sha is unknown to it. */
  note: string | null
}
