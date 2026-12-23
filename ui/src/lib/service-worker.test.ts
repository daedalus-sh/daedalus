import { readFileSync } from 'node:fs'
import { expect, it, vi } from 'vitest'

// public/sw.js, run with a stand-in for the worker around it.
const source = readFileSync(new URL('../../public/sw.js', import.meta.url), 'utf8')

type Listener = (event: unknown) => void
function worker(fetch: () => Promise<Response>, onLine = true) {
  const on: Record<string, Listener> = {}
  const self = {
    addEventListener: (name: string, f: Listener) => {
      on[name] = f
    },
  }
  new Function('self', 'fetch', 'navigator', source)(self, fetch, { onLine })
  return (path: string, { mode = 'navigate', method = 'GET' } = {}) => {
    const respondWith = vi.fn()
    on.fetch?.({ request: { mode, method, url: `https://box.example${path}` }, respondWith })
    return respondWith.mock.calls[0]?.[0] as Promise<Response> | undefined
  }
}
const down = () => Promise.reject(new TypeError('failed'))

it('answers for a page alone, and never for signing in or what is asked of the server', () => {
  const ask = worker(down)
  for (const page of ['/', '/apps', '/c/system?tab=updates', '/settings', '/accessible'])
    expect(ask(page), page).toBeDefined()
  for (const no of [
    '/access/sign-in',
    '/api/auth/end',
    '/api/healthz',
    '/operations/bootstrap',
    '/mcp',
    '/mcp/aoe',
    '/settings/github/callback?code=x',
  ])
    expect(ask(no), no).toBeUndefined()
  expect(ask('/assets/index-1.js', { mode: 'cors' })).toBeUndefined()
  expect(ask('/apps', { method: 'POST' })).toBeUndefined()
})

it("gives the server's own answer whenever there is one, and keeps none", async () => {
  const fresh = new Response('new', { status: 200 })
  expect(await worker(async () => fresh)('/')).toBe(fresh)
  const refused = new Response('', { status: 403 })
  expect(await worker(async () => refused)('/')).toBe(refused)
  expect(source).not.toMatch(/caches|indexedDB|importScripts/)
})

it('says whether it is the network or the server', async () => {
  const said = async (ask: ReturnType<typeof worker>) => (await ask('/apps'))?.text()
  expect(await said(worker(down))).toContain('The server does not answer')
  expect(await said(worker(down, false))).toContain('This device is offline')
  const proxy = await worker(async () => new Response('bad gateway', { status: 502 }))('/apps')
  expect(proxy?.status).toBe(503)
  expect(await proxy?.text()).toContain('The server does not answer')
})
