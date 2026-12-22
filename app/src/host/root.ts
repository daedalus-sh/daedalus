import type { RootOutcome } from './controller/generated'

// One root verb, the way a page wants it: the root helper's word (agent
// src/root/, nix/stacks/daedalus/controller.nix `root`), asked through the
// controller's `root.run` — the app's one door to root. The helper starts the
// verb's existing unit and answers when it has finished: `done` with the
// unit's words, `refused` with its reason (the unit refused — host/lib.sh
// `refuse` — or it was already running), `failed` when it failed. A call that
// could not be made at all (no controller, a timeout) is `failed` with why.
//
// There is no status file to poll: the answer IS the outcome, and while the
// verb runs the controller keeps its lines (`root.follow`).

export type RootAnswer = { outcome: RootOutcome; detail: string }
