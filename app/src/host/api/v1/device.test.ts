import { createHash } from 'node:crypto'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { runOnControllerSocket } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import type { EnrollmentDeviceParams } from '../../controller/generated'
import { identifyNodeToken } from '../../node-tokens'
import { type ApiDeps, handleApiV1, ROUTES } from './handle'

const token = `ddevice_${'Ab_-09'.repeat(7)}a`
const id = '0123456789abcdef'
const digest = createHash('sha256').update(token, 'ascii').digest('hex')
const dispatched = vi.hoisted(() => vi.fn())
vi.mock('../../../core/update-queue', () => ({
  clearQueue: () => dispatched('updates.queue_clear'),
  unqueueItem: (_: unknown, item: string) => dispatched('updates.queue_remove', item),
}))
vi.mock('../../mcp/ops', async (original) => ({
  ...(await original<typeof import('../../mcp/ops')>()),
  enqueue: (_: unknown, add: { container: string }) =>
    dispatched('updates.queue_add', add.container),
  runQueue: () => dispatched('updates.queue_run'),
}))
vi.mock('../../update-flow', () => ({
  runImageUpdate: (p: { targets: { container: string }[] }) =>
    dispatched('image.update', p.targets[0]?.container),
}))

vi.mock('../../contract/domains/site', () => ({
  siteIdentity: async () => ({ data: { hostname: 'fixture' } }),
}))
vi.mock('../../contract/domains/repo', () => ({
  repoFacts: async () => ({ available: false }),
}))

const calls: Omit<EnrollmentDeviceParams, 'digest'>[] = []
const decision = vi.fn()
const deps: ApiDeps = {
  identify: vi.fn(async () => null),
  stamp: vi.fn(),
  ctx: async () =>
    ({
      controller: {
        call: async (name: string, input: EnrollmentDeviceParams) => {
          if (name !== 'enrollment.device' || input.digest !== digest)
            throw new Error('unexpected authorization')
          calls.push({ method: input.method, route: input.route, operation: input.operation })
          return decision()
        },
      },
    }) as unknown as Ctx,
}

function request(method: string, path: string, body?: unknown, credential = token) {
  return new Request(`https://box.example/api/v1${path}`, {
    method,
    headers: { authorization: `Bearer ${credential}` },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
}

beforeEach(() => {
  calls.length = 0
  vi.stubEnv('DAEDALUS_ENROLLMENT_OWNER', 'rust')
  decision.mockReset().mockReturnValue({ id: null })
  dispatched.mockReset().mockReturnValue({ ok: true, id: 'ok', targets: [] })
  vi.spyOn(console, 'info').mockImplementation(() => undefined)
  vi.spyOn(console, 'warn').mockImplementation(() => undefined)
})
afterEach(() => {
  vi.unstubAllEnvs()
  vi.restoreAllMocks()
  expect(deps.identify).not.toHaveBeenCalled()
  expect(deps.stamp).not.toHaveBeenCalled()
})

it('checks every single-operation template, including concrete machine ids, before dispatch', async () => {
  for (const { method, path } of ROUTES) {
    if (['/updates/queue', '/updates/run'].includes(path)) continue
    const result = await handleApiV1(request(method, path.replace(':id', id)), deps)
    expect(result.status).toBe(401)
    expect(calls.splice(0)).toEqual([{ method, route: `/api/v1${path}`, operation: null }])
  }
})

it.each([
  ['/updates/queue', { add: { container: 'db' } }, 'updates.queue_add', ['db']],
  ['/updates/queue', { remove: 'db' }, 'updates.queue_remove', ['db']],
  ['/updates/queue', { clear: true }, 'updates.queue_clear', []],
  ['/updates/run', {}, 'updates.queue_run', []],
  ['/updates/run', { targets: [{ container: 'db' }] }, 'image.update', ['db']],
] as const)(
  'checks the exact operation once and rechecks on the next request (%s %j)',
  async (path, body, operation, args) => {
    decision.mockReturnValueOnce({ id })
    expect((await handleApiV1(request('POST', path, body), deps)).status).toBe(200)
    expect((await handleApiV1(request('POST', path, body), deps)).status).toBe(401)
    expect(calls).toEqual(Array(2).fill({ method: 'POST', route: `/api/v1${path}`, operation }))
    expect(dispatched).toHaveBeenCalledTimes(1)
    expect(dispatched).toHaveBeenCalledWith(operation, ...args)
    expect(console.info).toHaveBeenCalledWith(`[audit] node:${id} (${id}) POST /api/v1${path}`)
  },
)

it('rejects ambiguous, malformed and unselected requests before any controller work', async () => {
  for (const r of [
    request('GET', '/not-found'),
    request('GET', '/me', undefined, `${token}x`),
    request('GET', '/me', undefined, token.slice(0, -1)),
    request('GET', '/me', undefined, `${token.slice(0, -1)}!`),
    request('POST', '/updates/queue', { add: { container: 'db' }, clear: true }),
    request('POST', '/updates/run', { confirm: ['db'] }),
    request('POST', '/updates/run', { targets: [] }),
  ])
    expect((await handleApiV1(r, deps)).status).toBe(401)
  for (const owner of ['paused', 'legacy', 'legacy-returned']) {
    vi.stubEnv('DAEDALUS_ENROLLMENT_OWNER', owner)
    expect((await handleApiV1(request('GET', '/me'), deps)).status).toBe(401)
  }
  expect(calls).toHaveLength(0)
  expect(dispatched).not.toHaveBeenCalled()
  expect(await identifyNodeToken(token)).toBeNull()
})

it('never echoes controller failures or accepts a malformed id', async () => {
  decision
    .mockImplementationOnce(() => {
      throw new Error(token + digest)
    })
    .mockReturnValueOnce({ id: 'invalid' })
  for (let i = 0; i < 2; i++) {
    const r = await handleApiV1(request('GET', '/me'), deps)
    expect(r.status).toBe(401)
    expect(await r.json()).toEqual({
      error: { code: 'unauthorized', message: 'bad or missing node token' },
    })
  }
  expect(console.warn).not.toHaveBeenCalled()
  expect(console.info).not.toHaveBeenCalled()
})

it('checks the grant again on diagnostic confirmation and honors withdrawal', async () => {
  const nonce = '3'.repeat(32)
  const run = (confirm: boolean) => {
    const r = request('GET', confirm ? '/logs' : '/logs?container=test')
    r.headers.set(
      confirm ? 'x-controller-log-confirm' : 'x-controller-log-challenge',
      confirm ? nonce : `s-${nonce}`,
    )
    return runOnControllerSocket(() => handleApiV1(r, deps))
  }
  decision.mockReturnValueOnce({ id }).mockReturnValueOnce({ id })
  const grant = (await run(false)).headers.get('x-controller-log-grant')
  const actor = JSON.parse(Buffer.from(grant ?? '', 'base64url').toString()).actor
  expect((await run(true)).headers.get('x-controller-log-grant')).toBe(`${nonce}.${actor}`)
  expect((await run(true)).status).toBe(401)
  expect(calls).toHaveLength(3)
})

it('identifies the device without consulting a machine row', async () => {
  decision.mockReturnValueOnce({ id })
  const result = await handleApiV1(request('GET', '/me'), deps)
  expect(result.status).toBe(200)
  expect(await result.json()).toMatchObject({ node: { id, name: id, os: 'unknown' } })
})
