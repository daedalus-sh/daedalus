// The app's one door to the controller: the agent on the box, over the unix
// socket nix mounts into this container (CONTROLLER_SOCKET). The protocol is
// agent/README.md "Controller mode" and agent/src/controller/api/: newline-delimited
// JSON, `hello` first, answers matched by `id` because the agent runs
// requests concurrently. Every method is `call(method, params)`, typed by
// the generated `Methods` map and decoded by its answer's decoder (./wire.ts
// `ANSWERS`): an answer that does not decode fails the call as `protocol`.
//
// ONE connection per process. The agent serves at most 16 at once and turns
// the seventeenth away, so a connection per request — or one leaked per Vite
// reload — would lock the app out of its own box. The live client is kept on
// globalThis, and a re-evaluated copy of this module (HMR) closes the
// previous copy's before it takes the slot. It connects on the first call,
// not at import; a connection that closes is re-dialled by the next call —
// or at once, when the process wants the controller's events — and a dial
// that fails holds off the next for a backoff that doubles to ten seconds,
// answering `unreachable` meanwhile rather than hammering a controller that
// is down.
//
// No retry ladder: the socket is local, so a request either answers within
// the timeout or the controller is wedged, and asking again would only queue
// behind the first.

/**
 * How the one connection stands, for the shell's banner and the boards that
 * would otherwise read "no answer" as a verdict about the machines. `down`
 * holds from the first failure after the last good connection until the next
 * one, re-dials included, so it does not flicker between attempts.
 */
export type ControllerLink =
  | { state: 'idle' }
  | { state: 'not_configured' }
  | { state: 'connecting'; since: string }
  | {
      state: 'connected'
      since: string /** The controller's agent, as its hello said. */
      version: string
    }
  | { state: 'down'; since: string; error: string }

// ── the process's one client ────────────────────────────────────────────────
