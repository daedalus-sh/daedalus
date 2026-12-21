import type { ActionOutcome, Methods, SessionAction } from '../host/controller/generated'
import { servedByController } from '../host/controller-served'
import type { ClaudeCodeUpdateStatus, PinOutcome } from '../host/update-status'
import {
  asValidator,
  nullable,
  obj,
  oneOf,
  optional,
  str,
  withMessage,
} from '../lib/contract/decode'
import { nodeIdField } from '../lib/contract/fields'
import { adminFn, readFn } from './fn'

// Server functions behind the Claude tab: a node's report, Remote Control's
// restart, the per-session actions and this box's Claude Code pin. The first
// four are served by the controller since wave 6.3.6 (./controller-served.ts),
// the pin since 6.7.7. The box's own report is a System tab, loaded by
// fetchModuleBoards like the others.

/** Restart the Remote Control server: queued for its session, answered at once. */
export const restartClaudeFn = adminFn.handler(
  async (): Promise<Methods['claude.restart'][1]> => servedByController('claude.restart'),
)

/**
 * One verb on one Claude Code session — `resume`, `stop` or `remove` — on the
 * box (`node` null) or on a machine. Answers the request id at once; the
 * machine's roster reports the outcome under it (`fetchClaudeActionFn`).
 */
export const claudeSessionFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({
          node: optional(nullable(nodeIdField), null),
          action: oneOf<SessionAction>({ resume: true, stop: true, remove: true }),
          session: str,
        }),
        'expected a session verb',
      ),
    ),
  )
  .handler(
    async (): Promise<Methods['claude.session'][1] | Methods['nodes.claude_session'][1]> =>
      servedByController('claude.session'),
  )

/** How one verb request went — or null while the roster does not list it yet. */
export const fetchClaudeActionFn = readFn
  .validator(
    asValidator(
      withMessage(
        obj({ node: optional(nullable(nodeIdField), null), request: str }),
        'expected a request id',
      ),
    ),
  )
  .handler(async (): Promise<ActionOutcome | null> => servedByController('claude.action'))

/** The Claude page for one node: its row and its live status page. */
export const fetchNodeClaudeFn = readFn
  .validator(asValidator(withMessage(obj({ id: nodeIdField }), 'expected a node id')))
  .handler(
    async (): Promise<
      Awaited<ReturnType<typeof import('../lib/dashboard/node-claude').loadNodeClaude>>
    > => servedByController('claude.node_claude'),
  )

/* ── moving this box's Claude Code pin ────────────────────────────────── */

// Both answered by the controller (6.7.7, agent web/mcp/browser.rs): the
// app authorizes the call and keeps the reply type the page binds.
export const fetchClaudeCodeUpdateStatus = readFn.handler(
  async (): Promise<ClaudeCodeUpdateStatus> => {
    throw new Error('the Claude Code update status is served by the controller only')
  },
)

/**
 * Ask the host to pin the current Claude Code release and rebuild onto it.
 *
 * Nothing to validate: the request carries only the actor. Which release is
 * current, whether its manifest is signed by Anthropic's key, and whether
 * the box is in a state to take it are all the host's answers, reported
 * through the status file the caller polls.
 *
 * Note what `done` means here — pinned and pushed, with an engine update
 * asked for. The rebuild that actually installs it belongs to
 * `fetchEngineUpdateStatus`, which is what the page follows next.
 */
export const requestClaudeCodeUpdateFn = adminFn.handler(async (): Promise<PinOutcome> => {
  throw new Error('a Claude Code update is served by the controller only')
})
