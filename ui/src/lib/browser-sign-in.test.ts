import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  consolePrints,
  isAccessPage,
  people,
  post,
  readSession,
  recovery,
  recoveryKeyOf,
  session,
} from './browser-sign-in'

const answer = (status: number, body: unknown, type = 'application/json') =>
  new Response(typeof body === 'string' ? body : JSON.stringify(body), {
    status,
    headers: { 'content-type': type },
  })

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('the pages', () => {
  it('are the four, and nothing under the endpoints', () => {
    for (const p of [
      '/access',
      '/access/',
      '/access/sign-in',
      '/access/setup',
      '/access/recover',
    ]) {
      expect(isAccessPage(p)).toBe(true)
    }
    for (const p of [
      '/access/api/session',
      '/accessx',
      '/login',
      '/access/sign-in/x',
      '/access/recover/x',
    ]) {
      expect(isAccessPage(p)).toBe(false)
    }
  })
})

describe('the session', () => {
  it('reads each state the controller gives', () => {
    const limits = { maxSeconds: 28800, idleSeconds: 1800 }
    expect(readSession({ signedIn: false, ownerExists: false, limits })).toEqual({
      state: 'signed-out',
      ownerExists: false,
      passkeys: false,
      limits,
    })
    // A page at a home's own address may be opened with a passkey.
    expect(
      readSession({ signedIn: false, ownerExists: true, passkeys: true, limits }),
    ).toMatchObject({ state: 'signed-out', passkeys: true })
    expect(
      readSession({
        signedIn: true,
        ownerExists: true,
        limits,
        username: 'ana',
        role: 'owner',
        expiresAt: 100,
        idleAt: 50,
      }),
    ).toEqual({
      state: 'signed-in',
      username: 'ana',
      role: 'owner',
      expiresAt: 100,
      idleAt: 50,
      ownHome: false,
      limits,
    })
  })

  it('is off when what answered is not the door', async () => {
    expect(readSession('<html>')).toEqual({ state: 'off' })
    expect(readSession({ signedIn: true, role: 'root' })).toEqual({ state: 'off' })
    // Switched off, the app's own gate answers: a page, or a redirect.
    vi.stubGlobal('fetch', async () => answer(200, '<!doctype html>', 'text/html'))
    expect(await session()).toEqual({ state: 'off' })
    vi.stubGlobal('fetch', async () => answer(401, 'Unauthorized', 'text/plain'))
    expect(await session()).toEqual({ state: 'off' })
  })

  it('says so when the door is on and cannot answer', async () => {
    const message = 'Sign-in is unavailable on this controller right now. Try again shortly.'
    vi.stubGlobal('fetch', async () => answer(503, { error: 'unavailable', message }))
    expect(await session()).toEqual({ state: 'off', reason: message })
  })
})

describe('a POST', () => {
  it('is same-origin JSON, and a refusal comes back in useAction’s shape', async () => {
    const sent: RequestInit[] = []
    vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
      sent.push(init)
      return answer(401, { error: 'credentials', message: 'Wrong username or password.' })
    })
    expect(await post('sign-in', { username: 'ana', password: 'x' })).toEqual({
      ok: false,
      error: 'credentials',
      reason: 'Wrong username or password.',
    })
    expect(sent[0]).toMatchObject({
      method: 'POST',
      credentials: 'same-origin',
      redirect: 'manual',
      headers: { 'content-type': 'application/json' },
      body: '{"username":"ana","password":"x"}',
    })
  })

  it('says the door is off when nothing of it answers', async () => {
    vi.stubGlobal('fetch', async () => answer(404, '', 'text/plain'))
    expect(await post('sign-out')).toMatchObject({ ok: false, error: 'off' })
  })

  it('lists people for an owner and refuses anyone else', async () => {
    vi.stubGlobal('fetch', async () =>
      answer(200, {
        people: [
          {
            username: 'ana',
            role: 'owner',
            disabled: false,
            sessions: 2,
            pocketId: { subject: 'id-1', linkedAt: 5, linkedBy: 'ana' },
          },
          { username: 'ben', role: 'member', pocketId: { subject: 1 } },
          { username: 'odd', role: 'root' },
        ],
      }),
    )
    expect(await people()).toEqual([
      {
        username: 'ana',
        role: 'owner',
        disabled: false,
        sessions: 2,
        pocketId: { subject: 'id-1', linkedAt: 5, linkedBy: 'ana' },
      },
      { username: 'ben', role: 'member', disabled: false, sessions: 0, pocketId: null },
    ])
    vi.stubGlobal('fetch', async () =>
      answer(403, { error: 'forbidden', message: 'Only an owner can do that.' }),
    )
    expect(await people()).toMatchObject({ ok: false, error: 'forbidden' })
  })
})

describe('recovery', () => {
  it('finds the one key an answer carries, and nothing else', () => {
    expect(recoveryKeyOf({ recoveryKey: 'ABCDE-FGHJK' })).toBe('ABCDE-FGHJK')
    expect(recoveryKeyOf({ recoveryKey: null })).toBeNull()
    expect(recoveryKeyOf({ recoveryKey: '' })).toBeNull()
    expect(recoveryKeyOf({ ok: false, reason: 'x' })).toBeNull()
  })

  it('asks whether the box prints a code on its own screen', async () => {
    vi.stubGlobal('fetch', async () => answer(200, { consolePrint: true }))
    expect(await consolePrints()).toBe(true)
    vi.stubGlobal('fetch', async () => answer(200, { consolePrint: false }))
    expect(await consolePrints()).toBe(false)
    vi.stubGlobal('fetch', async () => answer(404, '', 'text/plain'))
    expect(await consolePrints()).toBe(false)
  })

  it('reads an owner’s recovery and refuses anyone else', async () => {
    vi.stubGlobal('fetch', async () =>
      answer(200, { keyMadeAt: 10, consoleUntil: null, consolePrint: true }),
    )
    const plain = { keyMadeAt: 10, consoleUntil: null, consolePrint: true }
    expect(await recovery()).toEqual({ ...plain, home: null })
    for (const [home, read] of [
      [
        { key: 'other', of: 'ana', computers: 2 },
        { key: 'other', of: 'ana', computers: 2 },
      ],
      [
        { key: 'none', of: null, computers: 1 },
        { key: 'none', of: null, computers: 1 },
      ],
      [{ key: 'else', computers: 1 }, null],
      [{ key: 'mine' }, null],
    ]) {
      vi.stubGlobal('fetch', async () => answer(200, { ...plain, home }))
      expect(await recovery()).toEqual({ ...plain, home: read })
    }
    vi.stubGlobal('fetch', async () =>
      answer(403, { error: 'forbidden', message: 'Only an owner can do that.' }),
    )
    expect(await recovery()).toMatchObject({ ok: false, error: 'forbidden' })
  })
})
