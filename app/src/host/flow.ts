// The skeleton every root verb that must refuse a second request while the
// host is busy shares: a promise chain and a `running` check. It has no
// arrangement left: host/apply-flow.ts went in wave 6.5.6 and the update
// flows in wave 6.7.7, all to the controller (agent web/mcp/writes.rs).
// `FlowOutcome` is still read, by host/update-status.ts. The steps are
//
//   check the input → refuse if the host is busy → prepare → start
//
// in that order, under one lock. The order is part of the contract: a
// malformed request is refused as malformed even while the host is busy, and
// nothing is prepared (the registry read, the site render) for a request that
// is about to be refused as busy. The start is the root helper's
// (host/root-verb.ts): answered once the verb's unit has started, and refused
// by the helper while another run of the verb is under way — so no request
// can sit unclaimed, and the helper is the last word on "one at a time".
//
// WHAT IS NOT HERE, on purpose.
//
// Who may call. The button's server function is an `adminFn` (server/fn.ts,
// which runs core/authz `assertAdmin()`), the MCP tool asks
// `assertMachineActor(proof)` — two different questions with one answer, the
// actor, which every flow takes as input. Same argument as
// core/builds/actions.ts: a flow that read the ambient request could not be
// called from /mcp, which has none.
//
// Waiting for the outcome. No flow waits: each returns the run's id the
// moment it has started and the caller polls the status file (the button's
// status query; the MCP tool hands its caller the id). A rebuild outlives any
// request that could wait on it.
//
// The gate and the flow are two things because Apply has two flows behind ONE
// lock: `runApply` and `runSecretApply` start the same verb, so they must
// share a chain, and `secretApplyBlocker` / `applyPreview` ask the gate its
// question without taking it.

export type FlowRefusal<C extends string> = { ok: false; code: C; reason: string }

/**
 * lib/result.ts's shape, flat: the started run's `id` and the flow's own
 * fields on success, a `code` beside the `reason` on failure. Flat because a
 * machine caller branches on `code` (the MCP tool prefixes it to the refusal;
 * the buttons show only the reason) — see lib/result.ts for why that is not a
 * nested `reason.code`.
 * `busy` is the gate's own code (and the helper's, for a run already under
 * way) and every flow can answer it; `unavailable` is a start that could not
 * be asked (no controller, no helper).
 */
export type FlowOutcome<T extends object, C extends string = never> =
  | ({ ok: true; id: string } & T)
  | FlowRefusal<C | 'busy' | 'unavailable'>
