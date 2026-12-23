import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { linkNow, reset } from './client/link'
import type { Answer, Client, Question } from './client/types'

// The seam without a server, as an app sees it: what is kept, what is refused,
// and when the page is told that the server is gone or back.

const info = { version: 1, revision: 'r1', allowed: ['apps.list', 'apps.save'], as: 'one Owner' }
const ok = (body: unknown): Answer => ({ status: 200, body })
const none = (trouble?: Answer['trouble']): Answer =>
  trouble ? { status: 0, body: undefined, trouble } : { status: 0, body: undefined }

const box = vi.hoisted(() => ({
  bootstrap: vi.fn(),
  ask: vi.fn(),
  keptBootstrap: vi.fn(),
  keptAsk: vi.fn(),
}))
vi.mock('./client/index.ts', () => ({
  client: {
    bootstrap: box.bootstrap,
    ask: box.ask,
    kept: { bootstrap: box.keptBootstrap, ask: box.keptAsk },
    computer: null,
    phone: {},
  } as unknown as Client,
}))

import { bootstrap, look, openKept, operation } from './operation'

const list = operation<undefined, string>('apps.list', 'R')
const save = operation<undefined, string>('apps.save', 'W')
const answers =
  (value: unknown) =>
  async (q: Question): Promise<Answer> =>
    ok({ version: 1, requestId: q.requestId, value })
const kept = (value: unknown, asOf: number) => async () => ({
  ...ok({ version: 1, requestId: 'then', value }),
  asOf,
})

beforeEach(() => {
  vi.useFakeTimers()
  reset()
  for (const f of Object.values(box)) f.mockReset()
  box.bootstrap.mockResolvedValue(ok(info))
  box.ask.mockImplementation(answers('live'))
  box.keptBootstrap.mockResolvedValue(null)
  box.keptAsk.mockResolvedValue(null)
})
afterEach(() => vi.useRealTimers())

const gone = (trouble: NonNullable<Answer['trouble']>) => {
  box.bootstrap.mockResolvedValue(none(trouble))
  box.ask.mockResolvedValue(none(trouble))
}

describe('an app without its server', () => {
  it('opens with what was kept, then with the server', async () => {
    box.keptBootstrap.mockResolvedValue({ ...ok(info), asOf: 1 })
    await openKept()
    expect(linkNow()).toMatchObject({ at: 'opening', ready: true })
    box.keptAsk.mockImplementation(kept('kept', 1000))
    expect(await list()).toBe('kept')
    expect(box.ask).not.toHaveBeenCalled()
    expect(linkNow().asOf).toBe(1000)
    await look()
    // What was kept is on the page: it is read again.
    expect(linkNow()).toMatchObject({ at: 'here', returns: 1 })
    expect(await list()).toBe('live')
  })

  it('waits for the server when nothing was kept, and says it is away when it is', async () => {
    await openKept()
    expect(linkNow().ready).toBe(false)
    gone('offline')
    await look()
    expect(linkNow()).toMatchObject({ at: 'away', trouble: 'offline', ready: false })
  })

  it('answers a read from what was kept once the server is gone, and says its age', async () => {
    await bootstrap()
    gone('offline')
    box.keptAsk.mockImplementation(kept('kept', 1000))
    expect(await list()).toBe('kept')
    expect(linkNow()).toMatchObject({ at: 'away', trouble: 'offline', asOf: 1000 })
    const asked = box.ask.mock.calls.length
    expect(await list()).toBe('kept')
    expect(box.ask.mock.calls.length).toBe(asked)
  })

  it('a read that is not kept says why', async () => {
    await bootstrap()
    gone('offline')
    await expect(list()).rejects.toMatchObject({ code: 'away', message: 'This device is offline.' })
  })

  it('refuses a change without sending it, and sends none later', async () => {
    await bootstrap()
    gone('offline')
    await look()
    await expect(save()).rejects.toMatchObject({ code: 'away' })
    expect(box.ask).not.toHaveBeenCalled()
    box.bootstrap.mockResolvedValue(ok(info))
    await look()
    await vi.advanceTimersByTimeAsync(60_000)
    expect(box.ask).not.toHaveBeenCalled()
  })

  it('one lost answer is not a server gone', async () => {
    await bootstrap()
    box.ask.mockResolvedValueOnce(none('server'))
    await expect(list()).rejects.toMatchObject({ code: 'unavailable' })
    expect(linkNow().at).toBe('here')
    // Nor is one lost look.
    box.bootstrap.mockResolvedValueOnce(none('server'))
    const looked = look()
    await vi.advanceTimersByTimeAsync(2_000)
    await looked
    expect(linkNow().at).toBe('here')
  })

  it("the proxy's own words for a server that is off count as no answer", async () => {
    await bootstrap()
    box.ask.mockResolvedValue({ status: 502, body: undefined })
    box.bootstrap.mockResolvedValue({ status: 502, body: undefined })
    const read = expect(list()).rejects.toMatchObject({ code: 'away' })
    await vi.advanceTimersByTimeAsync(2_000)
    await read
    expect(linkNow()).toMatchObject({ at: 'away', trouble: 'server' })
  })

  it('a read on its way ends when the server is known to be gone', async () => {
    await bootstrap()
    box.ask.mockReturnValue(new Promise(() => {}))
    box.bootstrap.mockResolvedValue(none('tunnel'))
    box.keptAsk.mockImplementation(kept('kept', 5))
    const read = list()
    await vi.advanceTimersByTimeAsync(6_000)
    expect(await read).toBe('kept')
    expect(linkNow().trouble).toBe('tunnel')
  })

  it('a change on its way then is not known, and is not repeated', async () => {
    await bootstrap()
    box.ask.mockReturnValue(new Promise(() => {}))
    box.bootstrap.mockResolvedValue(none('tunnel'))
    const change = expect(save()).rejects.toMatchObject({ code: 'unknown' })
    await vi.advanceTimersByTimeAsync(6_000)
    await change
    expect(box.ask).toHaveBeenCalledTimes(1)
  })

  it('the app out of sight says nothing of the server', async () => {
    await bootstrap()
    box.bootstrap.mockResolvedValue(none())
    await look()
    expect(linkNow().at).toBe('here')
  })

  it('a removed device may ask nothing and shows nothing', async () => {
    await bootstrap()
    gone('removed')
    await look()
    expect(linkNow()).toMatchObject({ at: 'away', trouble: 'removed', ready: false })
    await expect(list()).rejects.toMatchObject({ code: 'stale' })
    box.bootstrap.mockResolvedValue(ok(info))
    await look()
    expect(linkNow()).toMatchObject({ at: 'here', ready: true, returns: 1 })
  })

  it('goes on with a server that was updated meanwhile', async () => {
    await bootstrap()
    box.bootstrap.mockResolvedValue(ok({ ...info, revision: 'r2' }))
    box.ask.mockImplementation(async (q: Question) =>
      q.revision === 'r2' ? answers('new')(q) : { status: 412, body: undefined },
    )
    expect(await list()).toBe('new')
    expect(await save()).toBe('new')
    expect(linkNow().at).toBe('here')
  })

  it('says so when the server speaks another version', async () => {
    await bootstrap()
    box.bootstrap.mockResolvedValue(ok({ ...info, version: 2 }))
    await look()
    expect(linkNow().at).toBe('updated')
  })
})
