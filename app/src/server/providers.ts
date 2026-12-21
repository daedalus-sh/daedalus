import type { ActionOutcome } from '../host/controller/generated'
import { servedByController } from '../host/controller-served'
import {
  absent,
  asValidator,
  bool,
  is,
  literal,
  nullable,
  obj,
  withMessage,
} from '../lib/contract/decode'
import { nodeIdField, nonBlankField, strMax } from '../lib/contract/fields'
import { isProviderKind } from '../lib/providers/kinds'
import type { Result } from '../lib/result'
import { adminFn, readFn } from './fn'

// A provider's buttons: put a model into the accelerator or take it back
// out, follow the request, and Lemonade's own lifecycle (install or update,
// start or stop, always on) with its release notes. Served by the controller
// since wave 6.3.6 (./controller-served.ts): each verb goes to the machine's
// agent through it, and the page follows the request id it answers with
// `fetchProviderActionFn` (lib/follow-request.ts). The page names a MACHINE
// and a KIND, never an address.

/** The request id the outcome will be reported under, or why the verb was not sent. */
export type ModelActionResult = Result<string>

const kindField = withMessage(is(isProviderKind, 'a provider kind'), 'expected a provider kind')

/** A model id, as a request may carry one: a shape check, not a list. */
const modelField = nonBlankField('expected a model')

/** The fields in the order they are checked: kind, machine, model. */
const targetShape = {
  kind: kindField,
  machine: nonBlankField('expected the machine the provider runs on'),
  model: modelField,
}

const target = withMessage(obj(targetShape), 'expected a provider and a model')

/** Absent and null both mean "nothing to put down first". */
const replacingField = (v: unknown, p: string): string | null =>
  v === undefined || v === null ? null : nonBlankField('expected the model being replaced')(v, p)

/** Put a model down, freeing its accelerator memory and its file handle. */
export const unloadProviderModelFn = adminFn
  .validator(asValidator(target))
  .handler(
    async (): Promise<ModelActionResult> => servedByController('providers.unload_provider_model'),
  )

/** Put a different model of the same kind into the slot; the machine unloads first. */
export const loadProviderModelFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({
          ...targetShape,
          pinned: withMessage(bool, 'expected pinned to be true or false'),
          replacing: replacingField,
        }),
        'expected a provider and a model',
      ),
    ),
  )
  .handler(
    async (): Promise<ModelActionResult> => servedByController('providers.load_provider_model'),
  )

/** How one residency request stands: its ending, or null while it is not listed yet. */
export const fetchProviderActionFn = readFn
  .validator(
    asValidator(
      withMessage(
        obj({ machine: nodeIdField, request: nonBlankField('expected a request id') }),
        'expected a machine and a request id',
      ),
    ),
  )
  .handler(
    async (): Promise<ActionOutcome | null> => servedByController('providers.provider_action'),
  )

/* ── Lemonade's lifecycle: install or update, start or stop, always on ── */

/** A release tag, `v2026.40.0` or `2026.40.0`. */
const versionField = withMessage(strMax(64), 'expected a release tag')

/** Install or update Lemonade to `version`, or the newest release: the request id to follow. */
export const installProviderFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({ machine: nodeIdField, version: absent(versionField) }),
        'expected a machine and, optionally, a release',
      ),
    ),
  )
  .handler(async (): Promise<ModelActionResult> => servedByController('provider.install'))

/** Start or stop Lemonade, and keep it so: the request id to follow. */
export const powerProviderFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({ machine: nodeIdField, wanted: literal('start', 'stop') }),
        'expected a machine and start or stop',
      ),
    ),
  )
  .handler(async (): Promise<ModelActionResult> => servedByController('provider.power'))

/** Start Lemonade on its own with the logon (Windows) or the boot, or not. */
export const setProviderAlwaysOnFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({ machine: nodeIdField, on: withMessage(bool, 'expected on to be true or false') }),
        'expected a machine and on',
      ),
    ),
  )
  .handler(async (): Promise<Result<null>> => servedByController('provider.always_on'))

/** Lemonade's release notes from the running version up, on demand. */
export const fetchProviderNotesFn = readFn
  .validator(
    asValidator(
      withMessage(obj({ installed: nullable(strMax(64)) }), 'expected the running version'),
    ),
  )
  .handler(
    async (): Promise<
      Awaited<ReturnType<typeof import('../host/providers/lemonade-release').lemonadeNotes>>
    > => servedByController('providers.provider_notes'),
  )
