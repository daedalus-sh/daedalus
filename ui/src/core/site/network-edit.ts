import type { NetworkEditable } from './network-file'

// The Network screen's writer (wave 6.6.5): an edit to site/network.json goes
// into the site draft (./draft-store.ts) beside the site document's fields,
// and reaches the file with the next Apply, through the same preview, commit
// and rebuild as every other site edit (the controller's `apply.run`). Nothing here
// writes the file.
//
// An edit is checked against what the box was built with, the `connectivity`
// export (nix/stacks/daedalus/network-view.nix): a run moves only to an exit
// its module declares it eligible for, a forward proxy is chosen only for a
// direct client and only among the peers it is allowed, and an exit is
// removed only when nothing runs through it. The build checks the rest
// (allocations.nix, exit-placement.nix) and refuses the switch, not the box.

export type NetworkEdit =
  | { kind: 'run'; id: string; exit: string | null }
  | { kind: 'app'; id: string; exit: string | null }
  | { kind: 'proxy'; id: string; peer: string | null }
  | {
      kind: 'addExit'
      name: string
      vault: string
      keyExpiry: string
      reminderDates: readonly string[]
    }
  | { kind: 'removeExit'; name: string }

/** What the screen shows of the draft. */
export type NetworkDraft = {
  /** The parts as committed; null when the file cannot be read or decoded. */
  committed: NetworkEditable | null
  /** What an Apply would write now. */
  desired: NetworkEditable
  /** The bar's words for the difference. */
  changes: string[]
  /** Why an Apply carrying it would be refused, or null. */
  blocked: string | null
}
