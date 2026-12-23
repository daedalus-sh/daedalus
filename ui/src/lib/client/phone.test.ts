import { afterEach, describe, expect, it, vi } from 'vitest'
import { phone } from './phone'

const app = (postMessage: (text: string) => Promise<unknown>) => {
  vi.stubGlobal('webkit', { messageHandlers: { daedalus: { postMessage } } })
  vi.stubGlobal('document', { hidden: false })
  const client = phone()
  if (client === null) throw new Error('no app')
  return client
}
const question = { id: 'a.b', version: 1, requestId: 'r', revision: 'v', input: undefined }

afterEach(() => vi.unstubAllGlobals())

describe('the iPhone app as a client', () => {
  it('is not one in a browser, nor in another web view', () => {
    expect(phone()).toBeNull()
    vi.stubGlobal('webkit', { messageHandlers: {} })
    expect(phone()).toBeNull()
  })
  it('names an action and hands over no address', async () => {
    const post = vi.fn(async () => ({ status: 200, body: '{"value":1}', host: 'box' }))
    const said = await app(post).ask(question, AbortSignal.timeout(1000))
    expect(said).toEqual({ status: 200, body: { value: 1 } })
    expect(post).toHaveBeenCalledWith(
      '{"do":"act","question":{"id":"a.b","version":1,"requestId":"r","revision":"v"}}',
    )
  })
  it('learns where the box is from the app', async () => {
    const client = app(async () => ({ status: 200, body: '{}', host: 'box.example' }))
    expect(await client.reachable()).toBe(true)
    expect(client.host()).toBe('box.example')
  })
  it('a box that does not answer is out of reach', async () => {
    const client = app(() => Promise.reject(new Error('This device is offline.')))
    expect(await client.reachable()).toBe(false)
  })
  it('says nothing of the box while the app is out of sight', async () => {
    const post = vi.fn(() => Promise.reject(new Error('closed')))
    const client = app(post)
    vi.stubGlobal('document', { hidden: true })
    expect(await client.reachable()).toBe(true)
    expect(post).not.toHaveBeenCalled()
  })
  it('gives up when told to', async () => {
    const stop = new AbortController()
    const asked = app(() => new Promise(() => {})).ask(question, stop.signal)
    stop.abort(new Error('enough'))
    await expect(asked).rejects.toThrow('enough')
  })
})

describe('what the iPhone app kept', () => {
  it('is asked for by name, sends nothing on, and comes with its time', async () => {
    const post = vi.fn(
      async (): Promise<unknown> => ({ status: 200, body: '{"value":1}', host: 'box', asOf: 5 }),
    )
    const { kept } = app(post)
    expect(await kept?.ask(question)).toEqual({ status: 200, body: { value: 1 }, asOf: 5 })
    expect(post.mock.calls[0]).toEqual([
      '{"do":"act","question":{"id":"a.b","version":1,"requestId":"r","revision":"v"},"kept":true}',
    ])
    post.mockResolvedValue(null)
    expect(await kept?.bootstrap()).toBeNull()
    expect(post).toHaveBeenLastCalledWith('{"do":"bootstrap","kept":true}')
  })
  it('why there is no answer is what the app found', async () => {
    const client = app(async () => ({ status: 0, body: null, host: 'box', trouble: 'tunnel' }))
    expect(await client.ask(question, AbortSignal.timeout(1000))).toEqual({
      status: 0,
      body: undefined,
      trouble: 'tunnel',
    })
  })
})
