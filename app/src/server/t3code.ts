import { asValidator, bool, is, obj, withMessage } from '../lib/contract/decode'
import { adminFn, readFn } from './fn'

// The server functions behind System › T3 Code: the Restart
// (host/t3code.ts) and the switch on each project (core/site/hidden-projects.ts).
// Update is the shared version-update pair in server/versions.ts.

/** What a restart would end, read now: the confirm asks as it arms. */
export const fetchT3RestartConfirmFn = readFn.handler(async ({ context }) => {
  const { readT3RestartConfirm } = await import('../host/t3code')
  return readT3RestartConfirm(await context.ctx())
})

/** Old tabs have no preview binding. Never let them bypass the named action. */
export const restartT3CodeFn = adminFn.handler(async () => ({
  outcome: 'refused' as const,
  detail: 'Reload the page and preview the restart again.',
}))

const root = is((v): v is string => typeof v === 'string' && v.startsWith('/'), 'an absolute path')

/**
 * Show or hide one project in T3 Code. A site edit: it lands on the next
 * Apply, and nothing here rebuilds.
 */
export const setT3ProjectShownFn = adminFn
  .validator(asValidator(withMessage(obj({ root, shown: bool }), 'expected { root, shown }')))
  .handler(async ({ data, context }) => {
    const { setProjectShown } = await import('../core/site/hidden-projects')
    return setProjectShown(await context.ctx(), 't3code', data.root, data.shown)
  })
