// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  PinOutcome,
  ToolCopyOutcome,
  ToolsChange,
  ToolsPage,
  ToolsUpdateStatus,
} from '../lib/operation-types'

export const changeToolsFn = operation<
  ToolsChange,
  PinOutcome
>('tools.change', 'W')

export const fetchTools = operation<
  undefined,
  ToolsPage
>('tools.page', 'R')

export const updateToolCopyFn = operation<
  { computer: string; tool: string; path: string },
  ToolCopyOutcome
>('tools.update_copy', 'W')

export const fetchToolsUpdateStatus = operation<
  undefined,
  ToolsUpdateStatus
>('tools.update_status', 'R')
