import { asValidator, bool, is, obj, withMessage } from '../lib/contract/decode'
import { controllerOwned } from '../lib/controller-owned'
import { adminFn, readFn } from './fn'

// The server functions behind System › T3 Code: the Restart
// (host/t3code.ts) and the switch on each project, which the controller
// serves since 6.5.6.
// Update is the shared version-update pair in server/versions.ts.

/** What a restart would end, read now: the confirm asks as it arms. */
export const fetchT3RestartConfirmFn = readFn.handler(
  async (): Promise<string> => controllerOwned('t3code.t3_restart_confirm'),
)

/** Old tabs have no preview binding. Never let them bypass the named action. */
export const restartT3CodeFn = adminFn.handler(async () =>
  controllerOwned('t3code.restart_t3_code'),
)

const root = is((v): v is string => typeof v === 'string' && v.startsWith('/'), 'an absolute path')

/**
 * Show or hide one project in T3 Code. A site edit: it lands on the next
 * Apply, and nothing here rebuilds.
 */
export const setT3ProjectShownFn = adminFn
  .validator(asValidator(withMessage(obj({ root, shown: bool }), 'expected { root, shown }')))
  .handler(
    async (): Promise<{ ok: true } | { ok: false; reason: string }> =>
      controllerOwned('t3code.set_t3_project_shown'),
  )
