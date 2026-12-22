import { describe, expect, it } from 'vitest'
import { NO_ACTOR_REASON } from './auth'
import { allow, personAuthorization, signedIn } from './authz'
import { runOnControllerSocket } from './bridge'
import { controllerPerson, PERSON_HEADER, personOf, ROLE_HEADER } from './controller-person'

// Since 6.4.5 the controller's word on its socket is the only signed-in
// identity: no cookie counts, and the headers count nowhere else.

const told = (username: string, role: string, cookie = '') =>
  new Request('https://box.example/api/controller/bootstrap', {
    headers: {
      [PERSON_HEADER]: username,
      [ROLE_HEADER]: role,
      ...(cookie === '' ? {} : { cookie }),
    },
  })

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

describe('the controller’s word', () => {
  it('counts only on its socket', () => {
    const request = told('ana', 'owner')
    expect(controllerPerson(request)).toBeNull()
    expect(runOnControllerSocket(() => controllerPerson(request))).toEqual({
      username: 'ana',
      role: 'owner',
    })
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

  it('answers the request gate, and no cookie does', async () => {
    // A retired Pocket ID or local cookie beside nobody is still nobody.
    const cookie = '__Secure-authjs.session-token=x; daedalus_local=y'
    const nobody = new Request('https://box.example/', { headers: { cookie } })
    expect(await runOnControllerSocket(() => signedIn(nobody))).toBe(false)
    expect(await runOnControllerSocket(() => signedIn(told('ben', 'member', cookie)))).toBe(true)
    expect(await signedIn(told('ben', 'member'))).toBe(false)
  })
})
