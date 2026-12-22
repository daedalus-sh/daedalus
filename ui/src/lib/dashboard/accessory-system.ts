import type { NodeRow } from '../repo/nodes'
import type { NodeAccessory } from './node-system'

// The System page for a phone's watch (lib/agent/accessory.ts): a machine to
// look at, and nothing the box reaches. Everything here is read from its
// PHONE — the phone's row for whether there is a watch at all and what it is
// called, the phone's live sample over that for the facts — so the page is as
// old as the watch's last word to its phone.

export type AccessorySystemData = {
  /** `<phone id>.watch`. */
  id: string
  /** What the pages call it. */
  name: string
  /** The watch's facts, with Apple's watchOS list when asked for. */
  accessory: NodeAccessory
  /** The phone that reports it. */
  phone: NodeRow
  /** The facts are from the sample the controller holds now, not from what the row kept. */
  live: boolean
}
