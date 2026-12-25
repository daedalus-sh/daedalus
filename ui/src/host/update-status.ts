import type { FlowOutcome } from './flow'

// What the Updates page and its loaders read about the updates, now that
// the controller runs every one (Daedalus 1.0 wave 6.7.7). Nothing here
// starts, refuses or queues anything: the browser's Update buttons, the
// queue's edits and the restart are the controller's (agent
// web/mcp/browser.rs), as the MCP tools and the phone's already were.
//
// Two kinds of thing stay:
//   - the four verbs' status files, written by the Rust update driver
//     (agent/updates) as the run goes, decoded as the page has always read
//     them, with a run that ended without its last word read as failed
//     (host/root-verb.ts);
//   - the queue and its runs, read from the controller's store
//     (`updates.queue.read`, `updates.runs`), where they have been since
//     wave 6.7.3.
//
// And the types the server functions declare (server/updates.ts,
// versions.ts, claude.ts, host.ts), which the browser's generated client
// binds to: the answers the controller gives, in the shape Node gave them.

type State = 'idle' | 'running' | 'done' | 'failed'
// ── images ──────────────────────────────────────────────────────────────

/** One container a run moves, lockstep members nobody picked included. */
type ImageMove = {
  container: string
  repo: string
  fromTag: string
  fromDigest: string
  toTag: string
  toDigest: string
  /** False when this member was already on the target: reported, not hidden. */
  changed: boolean
}

export type ImageUpdateStatus = {
  id: string | null
  /** Every container the request named; lockstep members are in `moves`. */
  targets: string[]
  state: State
  phase: string
  error: string
  /** Empty until the driver has resolved what it intends to do. */
  moves: ImageMove[]
  startedAt: string | null
  finishedAt: string | null
  commit: string | null
}

/** `image.update`'s answer: the started run and what it moves, or why not. */
export type UpdateOutcome = FlowOutcome<
  { targets: { container: string; toTag: string | null }[] },
  'refused'
>

// ── the engine's pin ────────────────────────────────────────────────────

export type EngineUpdateStatus = {
  id: string | null
  state: State
  phase: string
  error: string
  /** The rev or version the lock held when the run started. */
  from: string
  /** Where it moved to; equal to `from` on a no-op. */
  to: string
  startedAt: string | null
  finishedAt: string | null
  /** The lock-bump commit, short. Empty until committed, and after a revert. */
  commit: string | null
}

/** `engine.update`'s and `tools.change`'s answer: the run, or why not. */
export type PinOutcome = FlowOutcome<Record<string, never>, 'refused'>

// ── the list of tools ───────────────────────────────────────────────────

export type ToolsUpdateStatus = {
  id: string | null
  state: State
  phase: string
  error: string
  /** The change, in words. */
  what: string
  tools: string[]
  commit: string | null
  rolledBack: boolean
  startedAt: string | null
  finishedAt: string | null
}

/** `tools.update_copy`'s answer: the request its computer's report will name, or why not. */
export type ToolCopyOutcome = FlowOutcome<Record<string, never>, 'refused'>

/** One change to the list (agent tools/src/list.rs `Change`). */
export type ToolsChange =
  | { do: 'update'; tools: Record<string, string> }
  | { do: 'back'; tool: string }
  | {
      do: 'add'
      tool: string
      computer: string
      mode: 'install' | 'take-over'
      /** Where the list has none yet. */
      version?: string
    }
  | { do: 'remove'; tool: string; computer: string }

// ── versions (a game server's own pins) ────────────────────

type VersionMove = { field: string; binding: string; from: string; to: string }

export type VersionUpdateStatus = {
  id: string | null
  target: string
  state: State
  phase: string
  error: string
  moves: VersionMove[]
  snapshot: string
  rolledBack: boolean
  startedAt: string | null
  finishedAt: string | null
  commit: string | null
}

/** `version.update`'s answer: the run and its target, or why not. */
export type VersionOutcome = FlowOutcome<{ target: string }, 'refused'>

// ── the restart ─────────────────────────────────────────────────────────

/** `host.request_reboot`'s answer. */
export type RebootAnswer =
  | { state: 'rebooting'; detail: string }
  | { state: 'unconfirmed' }
  | { state: 'refused'; reason: string }

// ── the queue, in the controller's store ────────────────────────────────
