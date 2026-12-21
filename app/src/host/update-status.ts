import type { Ctx } from '../core/ctx'
import {
  arrayOf,
  bool,
  type Decoder,
  literal,
  nullable,
  obj,
  optional,
  str,
} from '../lib/contract/decode'
import { isQueue, type QueueItem } from '../lib/update-queue'
import type { FlowOutcome } from './flow'
import { defineRootVerb } from './root-verb'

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
const STATE = optional(literal('idle', 'running', 'done', 'failed'), 'idle')

const rebuilt = (verb: string) => (s: { phase: string }) =>
  `The host agent ended during "${s.phase}" without reporting a result. ` +
  `The rebuild may or may not have completed — check \`journalctl -u 'daedalus-${verb}@*'\` ` +
  'and `git log` in the configuration checkout before retrying.'

// ── images ──────────────────────────────────────────────────────────────

/** One container a request names, and where it should go. */
export type ImageTarget = {
  container: string
  /** Absent means "re-resolve the tag it is already on". */
  toTag?: string
}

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

const image = defineRootVerb<ImageUpdateStatus>({
  verb: 'image-update',
  status: obj({
    id: optional(nullable(str), null),
    targets: optional(arrayOf(str), []),
    state: STATE,
    phase: optional(str, ''),
    error: optional(str, ''),
    moves: optional(
      arrayOf(
        obj({
          container: str,
          repo: str,
          fromTag: str,
          fromDigest: str,
          toTag: str,
          toDigest: str,
          changed: bool,
        }),
      ),
      [],
    ),
    startedAt: optional(nullable(str), null),
    finishedAt: optional(nullable(str), null),
    commit: optional(nullable(str), null),
  }),
  ended: rebuilt('image-update'),
})

export const readImageUpdateStatus = (ctx: Pick<Ctx, 'controller'>): Promise<ImageUpdateStatus> =>
  image.readStatus(ctx)

/** `image.update`'s answer: the started run and what it moves, or why not. */
export type UpdateOutcome = FlowOutcome<
  { targets: { container: string; toTag: string | null }[] },
  'refused'
>

// ── the engine and Claude Code pins ─────────────────────────────────────

type PinStatus = {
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
export type EngineUpdateStatus = PinStatus
export type ClaudeCodeUpdateStatus = PinStatus

const PIN_STATUS: Decoder<PinStatus> = obj({
  id: optional(nullable(str), null),
  state: STATE,
  phase: optional(str, ''),
  error: optional(str, ''),
  from: optional(str, ''),
  to: optional(str, ''),
  startedAt: optional(nullable(str), null),
  finishedAt: optional(nullable(str), null),
  commit: optional(nullable(str), null),
})

const engine = defineRootVerb<EngineUpdateStatus>({
  verb: 'engine-update',
  status: PIN_STATUS,
  ended: rebuilt('engine-update'),
})
const claudeCode = defineRootVerb<ClaudeCodeUpdateStatus>({
  verb: 'claude-code-update',
  status: PIN_STATUS,
  ended: (s) =>
    `The host agent ended during "${s.phase}" without reporting a result. ` +
    "Check `journalctl -u 'daedalus-engine-update@*'` and `git log` in the engine clone " +
    'before retrying.',
})

export const readEngineUpdateStatus = (ctx: Pick<Ctx, 'controller'>): Promise<EngineUpdateStatus> =>
  engine.readStatus(ctx)
export const readClaudeCodeUpdateStatus = (
  ctx: Pick<Ctx, 'controller'>,
): Promise<ClaudeCodeUpdateStatus> => claudeCode.readStatus(ctx)

/** `engine.update`'s and `claude_code.update`'s answer: the run, or why not. */
export type PinOutcome = FlowOutcome<Record<string, never>, 'refused'>

// ── versions (a game server's or T3 Code's own pins) ────────────────────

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

const version = defineRootVerb<VersionUpdateStatus>({
  verb: 'version-update',
  status: obj({
    id: optional(nullable(str), null),
    target: optional(str, ''),
    state: STATE,
    phase: optional(str, ''),
    error: optional(str, ''),
    moves: optional(arrayOf(obj({ field: str, binding: str, from: str, to: str })), []),
    snapshot: optional(str, ''),
    rolledBack: optional(bool, false),
    startedAt: optional(nullable(str), null),
    finishedAt: optional(nullable(str), null),
    commit: optional(nullable(str), null),
  }),
  ended: (s) =>
    `The host agent ended during "${s.phase}" without reporting a result. ` +
    "Check `journalctl -u 'daedalus-version-update@*'`, `git log` in the configuration checkout" +
    (s.snapshot === '' ? '' : `, and the pre-update snapshot ${s.snapshot}`) +
    ' before retrying.',
})

export const readVersionUpdateStatus = (
  ctx: Pick<Ctx, 'controller'>,
): Promise<VersionUpdateStatus> => version.readStatus(ctx)

/** `version.update`'s answer: the run and its target, or why not. */
export type VersionOutcome = FlowOutcome<{ target: string }, 'refused'>

// ── the restart ─────────────────────────────────────────────────────────

/** `host.request_reboot`'s answer. */
export type RebootAnswer =
  | { state: 'rebooting'; detail: string }
  | { state: 'unconfirmed' }
  | { state: 'refused'; reason: string }

// ── the queue, in the controller's store ────────────────────────────────

/** The queue is between owners, or the controller's copy cannot be used. */
const moving = (why: string) =>
  new Error(
    `The update queue is moving between the app and the controller (${why}); try again in a moment.`,
  )

/** The queue as the store holds it. */
export async function readQueue(ctx: Pick<Ctx, 'controller'>): Promise<QueueItem[]> {
  const q = await ctx.controller.call('updates.queue.read')
  if (q.owner !== 'rust' || q.paused) throw moving(`the store is ${q.owner}`)
  if (q.queue === null) throw moving('missing controller queue')
  let v: unknown
  try {
    v = JSON.parse(q.queue)
  } catch {
    throw moving('invalid controller queue')
  }
  if (!isQueue(v)) throw moving('the store holds a queue this app cannot read')
  return v
}

/** The store's update runs, newest last. */
export async function storeRuns(ctx: Pick<Ctx, 'controller'>) {
  const { runs } = await ctx.controller.call('updates.runs', {})
  return runs.slice(-20)
}
