// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'

export const restartT3CodeFn = operation<
  undefined,
  never
>('t3code.restart_t3_code', 'W')

export const setT3ProjectShownFn = operation<
  { root: string; shown: boolean },
  { ok: true } | { ok: false; reason: string }
>('t3code.set_t3_project_shown', 'W')

export const fetchT3RestartConfirmFn = operation<
  undefined,
  string
>('t3code.t3_restart_confirm', 'R')
