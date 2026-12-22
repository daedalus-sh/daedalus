import type { SecretKeyHistory } from '../../../lib/apps/secret-keys'

// /repo/repo.json — the configuration repository as the host sees it, and
// the state of the site directory inside it, published by
// daedalus-repo-snapshot (nix/stacks/daedalus/host/repo-snapshot.sh in the
// engine). The container never mounts the repository; this is the
// whole of what it may know about it.

type RepoCommit = { rev: string; subject: string; committedAt: string }

/**
 * What a REBUILD would see. A flake copies the working tree of tracked files,
 * so `clean`, `modified` and `staged` are all visible to nix; `untracked` is
 * not — the "file not found" trap — and is the one status that is a warning.
 * `unversioned` is a file in a directory git does not manage at all.
 */
export type SiteFileStatus =
  | 'absent'
  | 'untracked'
  | 'staged'
  | 'modified'
  | 'clean'
  | 'unversioned'

export type SiteFile = { status: SiteFileStatus; sha256: string | null }
/**
 * When each app secret was last written, and by whom: `<app> → <KEY> →
 * facts`.
 *
 * Derived from the git history of `site/vault/apps/<app>-env.sops` — the
 * newest commit whose diff added that key's line. Git IS the audit trail
 * here, and this is the only form of it the container can be shown: the
 * values are unreadable to it by design, so "who set this, and when" is
 * exactly as much as there is to say.
 */
type AppSecretHistory = Record<string, Record<string, SecretKeyHistory>>

export type SiteDir = {
  path: string
  exists: boolean
  /** The work tree the directory sits in; null = a plain directory. */
  toplevel: string | null
  /** That work tree is the configuration repository — the intended arrangement. */
  inThisRepo: boolean
  /** Every file daedalus writes there. */
  files: {
    'site.json': SiteFile
    'apps.json': SiteFile
    /** The machines (lib/nodes-file.ts). */
    'nodes.json': SiteFile
    'README.md': SiteFile
    'daedalus.json': SiteFile
  }
  /** Per-key git facts; see `AppSecretHistory`. */
  appSecrets: AppSecretHistory
}

/**
 * The engine as the configuration's `flake.lock` pins it — the `daedalus`
 * input's locked node. Null on a lock without that input and on a lock the
 * host could not read, and the Updates page says "unknown" for both rather
 * than guessing.
 *
 * `type` and `url` are the input as the host WROTE it: `git` with a
 * `file://` url is a local clone (the reference arrangement, where "latest"
 * is that clone's `main`), `github` is a published rev. The update agent
 * (nix/stacks/daedalus/host/engine-update.sh) branches on the same fields.
 */
export type EngineLock = {
  rev: string
  /** The locked commit's date, ISO 8601. */
  lastModified: string | null
  type: string
  url: string | null
  ref: string | null
}

/**
 * What git says about one `local` manual pin's file: the commit that set its
 * version line, and the commits to the file since, newest first (at most
 * 101). `unaskable`: the path or the version is not a plain one; `unread`: git
 * did not answer; `no-since`: no commit sets the version line. The rule is
 * in the controller's agent/src/service/web/feeds/local.rs.
 */
export type LocalPinFacts = {
  path: string
  version: string
  /** The declared sources the reading was made for. */
  sources: string[]
  state: 'read' | 'unread' | 'unaskable' | 'no-since'
  since: { rev: string; committedAt: string } | null
  commits: { rev: string; committedAt: string; subject: string }[]
}

export type RepoFacts = {
  path: string
  remote: string | null
  branch: string | null
  head: RepoCommit | null
  /** Tracked changes vs untracked files — counted apart because a rebuild
      sees the former and not the latter. */
  tree: { modified: number; untracked: number }
  /** Against the last ref a push or pull left; the snapshot never fetches. */
  upstream: { ref: string; ahead: number; behind: number } | null
  /** The most recent commit the apply agent authored. */
  lastApply: RepoCommit | null
  site: SiteDir
  /** The pinned engine; see `EngineLock`. */
  engine: EngineLock | null
  /** Manual pin id → its history facts; see `LocalPinFacts`. */
  localPins: Record<string, LocalPinFacts>
}
