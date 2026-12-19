import { randomBytes } from 'node:crypto'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Ctx } from '../ctx'
import { replaceCloudflareToken } from './cloudflare-token'
import { profilePicture, readAccount, resetPicture, updateProfile, uploadPicture } from './profile'

const effects = vi.hoisted(() => ({
  seal: vi.fn(async () => ({ ok: true, value: 'sealed' })),
  apply: vi.fn(async () => ({ ok: true, id: 'test' })),
}))
vi.mock('../vault', () => ({ sealForVault: effects.seal }))
vi.mock('../../host/apply-flow', () => ({ runSecretApply: effects.apply }))
vi.mock('../../host/contract/domains/publishing', () => ({
  publishingFacts: async () => ({ webApps: { 'pocket-id': { hostname: 'id.invalid' } } }),
}))

const ctx = {
  env: (name: string) => (name === 'CF_ZONE_ID' ? 'zone' : ''),
  secret: () => 'fixture',
} as unknown as Ctx
const writes: string[] = []
const call = () => replaceCloudflareToken(ctx, 'owner', randomBytes(24).toString('hex'))
const lost = () => {
  throw Error('reply lost')
}
const cut = () =>
  new Response(
    new ReadableStream({
      start(c) {
        c.error(Error('body interrupted'))
      },
    }),
  )
const faults = [
  ['lost response', lost],
  ['broken body', cut],
  ['provider error', () => new Response(null, { status: 503 })],
] as const

beforeEach(() => {
  writes.length = 0
  vi.clearAllMocks()
})
afterEach(() => vi.unstubAllGlobals())

function cloudflare(fail: string, answer: () => Response) {
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    const method = init.method ?? 'GET'
    if (method === 'GET')
      return Response.json({
        result: url.endsWith('/verify')
          ? { status: 'active' }
          : [{ id: 'zone', name: 'fixture.invalid' }],
      })
    writes.push(method)
    if (method === fail && writes.filter((m) => m === method).length === 1) return answer()
    return Response.json({ result: { id: 'record' } })
  })
}
test('a confirmed Cloudflare check applies exactly once', async () => {
  cloudflare('', lost)
  expect((await call()).ok).toBe(true)
  expect(writes).toEqual(['POST', 'DELETE'])
  expect(effects.seal).toHaveBeenCalledTimes(1)
  expect(effects.apply).toHaveBeenCalledTimes(1)
})
for (const method of ['POST', 'DELETE']) {
  for (const [kind, answer] of [...faults, ['missing receipt', () => Response.json({})] as const]) {
    test(`Cloudflare ${method} with ${kind} needs inspection before another write`, async () => {
      cloudflare(method, answer)
      const result = await call()
      expect(writes).toEqual(method === 'POST' ? ['POST'] : ['POST', 'DELETE'])
      expect(!result.ok && result.reason).toMatch(
        /could not confirm.*_daedalus-token-check\.fixture\.invalid/i,
      )
      expect(effects.seal).not.toHaveBeenCalled()
      expect(effects.apply).not.toHaveBeenCalled()
    })
  }
}
test('a refused DNS write still tells the operator which permission is missing', async () => {
  cloudflare('POST', () => new Response(null, { status: 403 }))
  const result = await call()
  expect(!result.ok && result.reason).toContain('DNS › Edit')
  expect(writes).toEqual(['POST'])
})
for (const operation of ['save', 'upload', 'reset']) {
  for (const [kind, answer] of faults) {
    test(`Pocket ID ${operation} with ${kind} is sent once and the next read is fresh`, async () => {
      const user = {
        id: operation + kind,
        username: 'fixture',
        disabled: false,
        emailVerified: true,
        isAdmin: true,
      }
      const who = { sub: user.id }
      let reads = 0
      vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
        if (!init.method) {
          reads++
          if (reads === 1) return lost()
          return Response.json(user)
        }
        writes.push(init.method)
        return writes.length === 1 ? answer() : Response.json(user)
      })
      const read = () => (operation === 'save' ? readAccount(ctx, who) : profilePicture(ctx, who))
      expect(await read()).not.toBeNull()
      const send = () =>
        operation === 'save'
          ? updateProfile(ctx, who, { displayName: 'edit' })
          : operation === 'reset'
            ? resetPicture(ctx, who)
            : uploadPicture(ctx, who, { contentType: 'image/png', base64: 'YQ==' })
      await expect(send()).rejects.toThrow(/could not confirm/i)
      expect(writes).toEqual([operation === 'reset' ? 'DELETE' : 'PUT'])
      const before = reads
      expect(await read()).not.toBeNull()
      expect(reads).toBeGreaterThan(before)
    })
  }
}
