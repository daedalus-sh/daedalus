import type { NixosRelease } from '../core/settings/types'
import type {
  EngineUpdateStatus,
  ImageUpdateStatus,
  PinOutcome,
  UpdateOutcome,
} from '../host/update-status'
import {
  arrayOf,
  asValidator,
  nullable,
  obj,
  optional,
  str,
  withMessage,
} from '../lib/contract/decode'
import { containerNameField, imageTargetField } from '../lib/contract/fields'
import type { UpdateNotes } from '../lib/dashboard/update-rows'
import type { QueueItem } from '../lib/update-queue'
import { adminFn, readFn } from './fn'

const queueForm = withMessage(
  obj({
    container: containerNameField('container'),
    toTag: nullable(str),
    tag: str,
    lockstep: arrayOf(str),
    ceremony: nullable(str),
    typed: str,
  }),
  'expected a queued pin',
)

// Server functions behind the Updates page and the Update button.
//
// Not part of a module loader: the loaders answer "what is this service
// doing", one tab at a time, and these answer "move this pin" — a write, its
// status, and the notes a person reads before deciding. The Update button also
// appears outside System (Gaming's Minecraft tab), so hanging these off one
// module's loader would be backwards.
//
// What a container name is lives in lib/contract/fields.ts.
//
// The controller answers every one of them before the app is asked
// (Daedalus 1.0 wave 6.7.7: agent web/mcp/browser.rs, `rust` in
// site/dispatch.json). The app authorizes the call; the validator and the
// reply type stay, as the door it authorizes and the type the page binds.
// A host that routes one here is told so.

const CONTROLLER = (what: string) => new Error(`${what} is served by the controller only`)

/**
 * The notes for one container, on demand. The controller answers it
 * (`updates.changelog`, agent web/feeds), before the app is asked; the
 * validator and the reply type stay, as the door it authorizes.
 */
export const fetchUpdateNotes = readFn
  .validator(
    asValidator(
      withMessage(obj({ container: containerNameField('container') }), 'expected a container'),
    ),
  )
  .handler(async (): Promise<UpdateNotes> => {
    throw new Error('update notes are read by the controller only')
  })

export const fetchImageUpdateStatus = readFn.handler(async (): Promise<ImageUpdateStatus> => {
  throw CONTROLLER('the image update status')
})

/**
 * Ask the host to move one or more pins and rebuild onto them.
 *
 * Returns as soon as the host's update has started, which is before it has
 * validated anything: a container may not be pinned, may be declared not
 * updatable, or the registry may refuse its tag. All three are reported
 * through the status file, which the caller polls — the same contract Apply
 * has, and the reason the button shows a phase rather than a spinner.
 *
 * Always a list, even for one: the button and the queue are the same call, so
 * there is no single-container path that could behave differently from the
 * batch one.
 *
 * The validator says what the MCP `image.update` tool's schema says: both are
 * doors onto the same flow (agent web/mcp/writes.rs `image_flow`), and a
 * request one refuses is not one the other should publish to the host.
 * `confirm` is the names the operator typed into the rows' ceremony fields;
 * the flow decides whether they cover every target that owes one. `reviewed`
 * is the queue the page showed: it runs the stored queue only while that is
 * still the same, pin for pin.
 */
export const requestImageUpdateFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({
          targets: arrayOf(imageTargetField),
          confirm: optional(arrayOf(str), []),
          reviewed: optional(arrayOf(queueForm), []),
        }),
        'expected a list of targets',
      ),
    ),
  )
  .handler(async (): Promise<UpdateOutcome> => {
    throw CONTROLLER('an image update')
  })

// ── the engine ────────────────────────────────────────────────────────────
//
// The same pair for the engine's own pin: its status, and the one request.
// Beside the image functions rather than in a module of their own because
// the Updates page is the only page either is on, and the button is the same
// gesture one card up.

export const fetchEngineUpdateStatus = readFn.handler(async (): Promise<EngineUpdateStatus> => {
  throw CONTROLLER('the engine update status')
})

/**
 * Ask the host to move the engine's pin to the clone's `main` and rebuild.
 *
 * Nothing to validate: the request carries only the actor. What "latest" is,
 * and whether the box is in a state to take it (no engine override, the
 * clone not diverged), is the host's answer — reported through the status
 * file the caller polls, like every other root verb.
 */
export const requestEngineUpdateFn = adminFn.handler(async (): Promise<PinOutcome> => {
  throw CONTROLLER('an engine update')
})

/**
 * Where the NixOS release stands — the live half of the NixOS card. The
 * controller answers it (`updates.nixos_release`, agent edge feed/live/nixos.rs).
 */
export const fetchNixosRelease = readFn.handler(async (): Promise<NixosRelease> => {
  throw new Error('the NixOS release is read by the controller only')
})

/** Put a pin on the queue the Updates tab and the MCP tools share. */
export const queueUpdateFn = adminFn
  .validator(asValidator(queueForm))
  .handler(async (): Promise<QueueItem[]> => {
    throw CONTROLLER('the update queue')
  })

export const unqueueUpdateFn = adminFn
  .validator(
    asValidator(
      withMessage(obj({ container: containerNameField('container') }), 'expected a container'),
    ),
  )
  .handler(async (): Promise<QueueItem[]> => {
    throw CONTROLLER('the update queue')
  })

export const clearUpdateQueueFn = adminFn
  .validator(asValidator(obj({ completed: optional(arrayOf(queueForm), []) })))
  .handler(async (): Promise<QueueItem[]> => {
    throw CONTROLLER('the update queue')
  })
