import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Ctx } from '../ctx'
import { profilePicture, readAccount, resetPicture, updateProfile, uploadPicture } from './profile'

vi.mock('../../host/contract/domains/publishing', () => ({
  publishingFacts: async () => ({ webApps: { 'pocket-id': { hostname: 'id.invalid' } } }),
}))

const ctx = {
  env: () => '',
  secret: () => 'fixture',
} as unknown as Ctx
const writes: string[] = []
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
})
afterEach(() => vi.unstubAllGlobals())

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
