import { describe, expect, it } from 'vitest'
import { ADMIN_GROUP, groupsOf, isAdmin, NO_ACTOR_REASON, NOT_ADMIN_REASON } from './auth'
import { type Authorization, allow, assertMachineActor } from './authz'

// `allow` is the whole authorization decision as a pure function, which is why
// it is exported apart from the request-reading `authorize`: the interesting
// cases are the combinations of (signed in?) x (admin?), and none of them
// should need a request to state.

describe('reading the groups claim', () => {
  it('keeps the strings of a list', () => {
    expect(groupsOf([ADMIN_GROUP, 'family'])).toEqual([ADMIN_GROUP, 'family'])
    expect(groupsOf(['family', 1, null, '  '])).toEqual(['family'])
  })

  it('reads every other shape as no groups at all', () => {
    // A claim is the provider's to shape. All of these must be "not an admin",
    // never an exception on a page that was only reading.
    for (const raw of [undefined, null, '', 'admins', '["admins"]', { groups: ['admins'] }, 1]) {
      expect(groupsOf(raw), String(raw)).toEqual([])
      expect(isAdmin(groupsOf(raw)), String(raw)).toBe(false)
    }
  })

  it('does not treat a lookalike group as the admin group', () => {
    for (const g of ['admin', 'Admins', 'admins-readonly', 'superadmins']) {
      expect(isAdmin([g]), g).toBe(false)
    }
    expect(isAdmin(['family', ADMIN_GROUP])).toBe(true)
  })
})

/** A decision, spelled out so each test names only what it is about. */
const decision = (o: Partial<Authorization>): Authorization => ({
  actor: { ok: true, value: 'op@example.test' },
  admin: true,
  ...o,
})

describe('the decision', () => {
  it('lets an admin through, and names them', () => {
    expect(allow(decision({}))).toEqual({ ok: true, value: 'op@example.test' })
  })

  it('refuses a signed-in non-admin', () => {
    expect(allow(decision({ admin: false }))).toEqual({ ok: false, reason: NOT_ADMIN_REASON })
  })

  it('answers "not signed in" ahead of "not an admin"', () => {
    // Both are wrong, but they send the operator to different places: one is
    // a broken forward-auth gate, the other is a group they are not in.
    const anonymous = { ok: false as const, reason: NO_ACTOR_REASON }
    expect(allow(decision({ actor: anonymous, admin: false }))).toEqual(anonymous)
  })
})

describe('the machine door', () => {
  // A paired device has no session and no groups header. `assertMachineActor`
  // is the ONE place that authorises it, so it can never become the bypass
  // flag it exists instead of.

  it('names a paired device’s writes by the device, through its own door', () => {
    expect(
      assertMachineActor({
        door: 'node-token',
        node: { id: '0123456789abcdef', name: 'Santi’s iPhone' },
        state: 'approved',
      }),
    ).toBe('node:Santi’s iPhone')
  })

  it('refuses a device that is not approved, or that names nothing', () => {
    for (const state of ['revoked', 'pending', '']) {
      expect(() =>
        assertMachineActor({ door: 'node-token', node: { id: 'a', name: 'x' }, state }),
      ).toThrow(/not approved/)
    }
    expect(() =>
      assertMachineActor({ door: 'node-token', node: { id: 'a', name: ' ' }, state: 'approved' }),
    ).toThrow(/no device/)
  })

  it('refuses a door it does not know', () => {
    // The `door` field is not decoration: a future machine caller gets its own
    // value here and its own review, rather than inheriting this one's licence.
    expect(() =>
      assertMachineActor({
        door: 'mcp-token' as 'node-token',
        node: { id: 'a', name: 'x' },
        state: 'approved',
      }),
    ).toThrow(/unknown machine door/)
  })
})
