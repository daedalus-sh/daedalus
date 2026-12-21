import type { VersionOutcome, VersionUpdateStatus } from '../host/update-status'
import { asValidator, obj, str, withMessage } from '../lib/contract/decode'
import { stringMapField } from '../lib/contract/fields'
import { adminFn, readFn } from './fn'

// The server functions behind a stack's version-update button. The
// controller answers both (Daedalus 1.0 wave 6.7.7, agent
// web/mcp/browser.rs): the update starts there, a T3 Code one only with the
// values the host offered, and the page polls the status file the driver
// writes. The app authorizes the call; the validator and the reply type stay,
// as the door it authorizes and the type the page binds.

export const fetchVersionUpdateStatus = readFn.handler(async (): Promise<VersionUpdateStatus> => {
  throw new Error('the version update status is served by the controller only')
})

export const requestVersionUpdateFn = adminFn
  .validator(
    asValidator(
      withMessage(obj({ target: str, values: stringMapField }), 'expected { target, values }'),
    ),
  )
  .handler(async (): Promise<VersionOutcome> => {
    throw new Error('a version update is served by the controller only')
  })
