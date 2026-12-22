import { asValidator, obj, withMessage } from '../lib/contract/decode'
import { moduleIdField } from '../lib/contract/fields'
import { controllerOwned } from '../lib/controller-owned'
import { readFn } from './fn'

// The dots on a module page's sub-tab row.
//
// Its own server function rather than a field on the boards payload, because
// the tab row is the one part of a module page that renders before anything
// is fetched: the boards fan out across a dozen services and the dots are one
// controller read. Hanging the dots off the boards would hold the whole row
// hostage to the slowest upstream on the page, in order to draw a circle.
// The controller computes it (agent/src/service/web/site/shell.rs).

/** Tab id → is its subject answering. `null` = nothing probes it. */
export type TabStatus = Record<string, boolean | null>

export const fetchTabStatus = readFn
  .validator(asValidator(withMessage(obj({ module: moduleIdField }), 'expected a module')))
  .handler(async (): Promise<TabStatus> => controllerOwned('tab_status.tab_status'))
