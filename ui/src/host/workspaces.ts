// Project workspaces: the working clones under ~/projects on the host, where
// a Claude Code session works on a project directly from this box.
//
// Two channels, the standard pair. Facts arrive via the /workspaces snapshot
// (published by daedalus-workspace-{publish,sync}, nix/stacks/daedalus/
// daedalus-snapshots.nix — live git state per clone plus its last sync
// outcome). The one action — "make this repo's workspace
// exist and make it current" — goes to the root helper as a repo slug
// (`workspace-clone`); the host clones over the operator's SSH identity,
// which is a push-capable credential this container must never hold.
//
// Keeping current is the host's job, not a button: hosted apps' workspaces
// pull right after each deploy lands (a path unit on the deploy state files),
// everything else every 30 minutes. The button exists for the first clone,
// and doubles as "pull now" because the host treats a clone of an existing
// workspace as exactly that.

type WorkspaceSync = {
  /** ok | dirty (left alone) | blocked (not fast-forwardable) | failed. */
  result: string
  detail: string
  at: string
}

export type Workspace = {
  /** Directory name under the workspace root. */
  name: string
  /** owner/name GitHub slug, null when origin points somewhere else. */
  remote: string | null
  branch: string | null
  head: string | null
  headAt: string | null
  dirty: boolean
  /** Commits vs upstream; null when the branch tracks nothing. */
  ahead: number | null
  behind: number | null
  sync: WorkspaceSync | null
}
