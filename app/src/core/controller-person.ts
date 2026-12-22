import { onControllerSocket } from './bridge'

// Who is signed in. Since wave 6.4.5 the controller's own session
// (agent/src/service/web/access.rs) is the only browser authority, and the
// panel's Auth.js sign-in and break-glass local login are gone. The
// controller decides every operation before forwarding it, and each forward
// on its private socket says who the browser is: the username in
// `x-controller-person` and that person's role now in `x-controller-role`.
// This file reads those two headers, and nothing else in the app decides who
// is signed in.
//
// THE SOCKET IS THE PROOF. The headers count only on a request that arrived
// on the controller's Unix socket (core/bridge.ts `onControllerSocket`, a
// fact of the listener, never of a header), and the controller builds every
// forward from an allow-list that never carries them, so a browser cannot
// send them through. The host runs `fleet.daedalus.browserSignIn = "only"`
// (nix/stacks/daedalus/access.nix asserts it), the one mode in which the
// controller writes them.

export const PERSON_HEADER = 'x-controller-person'
export const ROLE_HEADER = 'x-controller-role'

export type PersonRole = 'owner' | 'member' | 'guest'
export type ControllerPerson = { username: string; role: PersonRole }

/** The controller's rule for a username (agent/people `valid_username`). */
const USERNAME = /^[a-z0-9][a-z0-9._-]{1,31}$/

const isRole = (v: string | null): v is PersonRole =>
  v === 'owner' || v === 'member' || v === 'guest'

/** The two headers as the controller sent them, or null for anything else. */
export function personOf(headers: Headers): ControllerPerson | null {
  const username = headers.get(PERSON_HEADER)
  const role = headers.get(ROLE_HEADER)
  if (username === null || !USERNAME.test(username) || !isRole(role)) return null
  return { username, role }
}

/**
 * Who the controller says this request's browser is, or null: nobody, or a
 * request that did not come on its socket.
 */
export function controllerPerson(request: Request): ControllerPerson | null {
  if (!onControllerSocket()) return null
  return personOf(request.headers)
}
