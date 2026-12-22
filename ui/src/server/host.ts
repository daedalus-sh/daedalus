// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  RebootAnswer,
} from '../lib/operation-types'

export const requestRebootFn = operation<
  undefined,
  RebootAnswer
>('host.request_reboot', 'W')
