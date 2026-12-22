import type { EnrollPage, Outcome } from '../host/enroll'
import { asValidator, obj, withMessage } from '../lib/contract/decode'
import { strMax } from '../lib/contract/fields'
import { controllerOwned } from '../lib/controller-owned'
import { adminFn, readFn } from './fn'

// Behind a Mac's log-in page (routes/agent.enroll.tsx;
// agent/src/service/web/site/enroll.rs is the flow).

/** The page, for the request it was loaded by. */
export const fetchEnrollPageFn = readFn.handler(
  async (): Promise<EnrollPage> => controllerOwned('enroll.enroll_page'),
)

/**
 * Confirm: the page's token, which names the machine the page showed. The
 * machine's loopback URL to go to, or why not with nothing changed.
 */
export const confirmEnrollFn = adminFn
  .validator(asValidator(withMessage(obj({ token: strMax(64) }), 'expected the page’s token')))
  .handler(
    async (): Promise<Outcome<{ callback: string; nodeId: string }>> =>
      controllerOwned('enroll.confirm_enroll'),
  )
