// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  ActionOutcome,
  ClaudeCodeUpdateStatus,
  Methods,
  NodeClaudeData,
  PinOutcome,
  SessionAction,
} from '../lib/operation-types'

export const fetchClaudeActionFn = operation<
  { node?: string | null; request: string },
  ActionOutcome | null
>('claude.action', 'R')

export const fetchClaudeCodeUpdateStatus = operation<
  undefined,
  ClaudeCodeUpdateStatus
>('claude.claude_code_update_status', 'R')

export const fetchNodeClaudeFn = operation<
  { id: string },
  NodeClaudeData | null
>('claude.node_claude', 'R')

export const restartClaudeFn = operation<
  undefined,
  Methods['claude.restart'][1]
>('claude.restart', 'W')

export const claudeSessionFn = operation<
  { node?: string | null; action: SessionAction; session: string },
  Methods['claude.session'][1] | Methods['nodes.claude_session'][1]
>('claude.session', 'W')

export const requestClaudeCodeUpdateFn = operation<
  undefined,
  PinOutcome
>('claude_code.update', 'W')
