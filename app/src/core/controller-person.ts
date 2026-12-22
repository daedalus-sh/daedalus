import { env } from '../host/env'
import { onControllerSocket } from './bridge'

// Wave 6.4.5's switch, the app's half: who is signed in once the legacy
// panel sign-in is off (`fleet.daedalus.browserSignIn = "only"`, which sets
// PANEL_SIGNIN=controller here).
//
// Off, the controller's own session (agent/src/service/web/access.rs) is the
// only browser authority. It decides every operation before forwarding it,
// and each forward on its private socket says who the browser is: the
// username in `x-controller-person` and that person's role now in
// `x-controller-role`. This file reads those two headers, and nothing else
// in the app decides who is signed in: Auth.js (core/session.ts) reads no
// cookie and serves no endpoint, and the break-glass local login
// (core/local-login.ts) answers as switched off.
//
// THE SOCKET IS THE PROOF. The headers count only on a request that arrived
// on the controller's Unix socket (core/bridge.ts `onControllerSocket`, a
// fact of the listener, never of a header), and the controller builds every
// forward from an allow-list that never carries them, so a browser cannot
// send them through. With PANEL_SIGNIN unset they are never read at all, and
// both legacy doors answer as they did: that is the way back.

export const PERSON_HEADER = 'x-controller-person'
export const ROLE_HEADER = 'x-controller-role'

export type PersonRole = 'owner' | 'member' | 'guest'
export type ControllerPerson = { username: string; role: PersonRole }

/** The controller's rule for a username (agent/people `valid_username`). */
const USERNAME = /^[a-z0-9][a-z0-9._-]{1,31}$/

const isRole = (v: string | null): v is PersonRole =>
  v === 'owner' || v === 'member' || v === 'guest'

/** Whether the legacy panel sign-in is off on this host. */
export const legacySignInOff = (): boolean => env.get('PANEL_SIGNIN') === 'controller'

/** The two headers as the controller sent them, or null for anything else. */
export function personOf(headers: Headers): ControllerPerson | null {
  const username = headers.get(PERSON_HEADER)
  const role = headers.get(ROLE_HEADER)
  if (username === null || !USERNAME.test(username) || !isRole(role)) return null
  return { username, role }
}

/**
 * Who the controller says this request's browser is, or null: nobody, the
 * legacy sign-in still on, or a request that did not come on its socket.
 */
export function controllerPerson(request: Request): ControllerPerson | null {
  if (!legacySignInOff() || !onControllerSocket()) return null
  return personOf(request.headers)
}
