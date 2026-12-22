import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { NO_ACTOR_REASON } from './auth'
import { allow, personAuthorization, signedIn } from './authz'
import { runOnControllerSocket } from './bridge'
import {
  controllerPerson,
  legacySignInOff,
  PERSON_HEADER,
  personOf,
  ROLE_HEADER,
} from './controller-person'
import { defaultStore } from './local-login'
import { actorOf, authEndpoint, sessionOf } from './session'

// Wave 6.4.5's switch, the app's half: with PANEL_SIGNIN=controller the
// controller's word on its socket is the only signed-in identity, Auth.js
// and the local login answer as off, and unset nothing of it is read.

const told = (username: string, role: string, cookie = '') =>
  new Request('https://box.example/api/controller/bootstrap', {
    headers: {
      [PERSON_HEADER]: username,
      [ROLE_HEADER]: role,
      ...(cookie === '' ? {} : { cookie }),
    },
  })

// Every Auth.js variable set, so "nothing answers" is the switch, never a
// missing configuration.
const LEGACY = {
  AUTH_SECRET: 'a'.repeat(32),
  OIDC_ISSUER_URL: 'https://id.example',
  OIDC_CLIENT_ID: 'daedalus',
  OIDC_CLIENT_SECRET: 's',
}
let saved: Record<string, string | undefined>
beforeEach(() => {
  saved = Object.fromEntries(
    ['PANEL_SIGNIN', ...Object.keys(LEGACY)].map((k) => [k, process.env[k]]),
  )
  Object.assign(process.env, LEGACY)
})
afterEach(() => {
  for (const [k, v] of Object.entries(saved)) {
    if (v === undefined) delete process.env[k]
    else process.env[k] = v
  }
})
const off = () => {
  process.env.PANEL_SIGNIN = 'controller'
}

describe('the two headers', () => {
  it('reads a username and a role as the controller writes them', () => {
    expect(personOf(told('ana', 'owner').headers)).toEqual({ username: 'ana', role: 'owner' })
    expect(personOf(told('ben.k', 'member').headers)).toEqual({ username: 'ben.k', role: 'member' })
    expect(personOf(told('cy', 'guest').headers)).toEqual({ username: 'cy', role: 'guest' })
  })
  it('reads anything else as nobody', () => {
    const cases: [string, string][] = [
      ['ana', 'admin'],
      ['ana', ''],
      ['Ana', 'owner'],
      ['a', 'owner'],
      ['ana@example.com', 'owner'],
      ['', 'owner'],
    ]
    for (const [u, r] of cases) {
      expect(personOf(told(u, r).headers), `${u}/${r}`).toBeNull()
    }
    expect(personOf(new Headers({ [PERSON_HEADER]: 'ana' }))).toBeNull()
  })
})

describe('the switch', () => {
  it('counts the controller’s word only with the legacy sign-in off, and only on its socket', () => {
    const request = told('ana', 'owner')
    expect(legacySignInOff()).toBe(false)
    expect(runOnControllerSocket(() => controllerPerson(request))).toBeNull()
    off()
    expect(legacySignInOff()).toBe(true)
    expect(controllerPerson(request)).toBeNull()
    expect(runOnControllerSocket(() => controllerPerson(request))).toEqual({
      username: 'ana',
      role: 'owner',
    })
    process.env.PANEL_SIGNIN = 'Controller'
    expect(runOnControllerSocket(() => controllerPerson(request))).toBeNull()
  })

  it('makes an owner an admin, and a member or guest neither', () => {
    expect(allow(personAuthorization({ username: 'ana', role: 'owner' }))).toEqual({
      ok: true,
      value: 'ana',
    })
    expect(personAuthorization({ username: 'ben', role: 'member' })).toEqual({
      actor: { ok: true, value: 'ben' },
      admin: false,
      role: 'member',
    })
    expect(allow(personAuthorization({ username: 'cy', role: 'guest' })).ok).toBe(false)
    expect(personAuthorization(null)).toEqual({
      actor: { ok: false, reason: NO_ACTOR_REASON },
      admin: false,
    })
  })

  it('answers the request gate from the controller alone', async () => {
    off()
    // A Pocket ID or local cookie beside nobody is still nobody.
    const cookie = '__Secure-authjs.session-token=x; daedalus_local=y'
    const nobody = new Request('https://box.example/', { headers: { cookie } })
    expect(await runOnControllerSocket(() => signedIn(nobody))).toBe(false)
    expect(await runOnControllerSocket(() => signedIn(told('ben', 'member', cookie)))).toBe(true)
    expect(await signedIn(told('ben', 'member'))).toBe(false)
  })

  it('shuts Auth.js and the local login', async () => {
    off()
    const cookie = '__Secure-authjs.session-token=x'
    const request = new Request('https://box.example/', { headers: { cookie } })
    expect(await sessionOf(request)).toBeNull()
    for (const action of ['start', 'end', 'callback/pocket-id', 'error']) {
      const res = await authEndpoint(new Request(`https://box.example/api/auth/${action}`))
      expect(res.status, action).toBe(404)
    }
    expect(await defaultStore().enabled()).toBe(false)
    expect(await runOnControllerSocket(() => actorOf(told('ana', 'owner')))).toEqual({
      ok: true,
      value: 'ana',
    })
    expect((await actorOf(told('ana', 'owner'))).ok).toBe(false)
  })
})
