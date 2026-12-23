import { afterEach, describe, expect, it, vi } from 'vitest'
import { desktop } from './desktop'

const app = (invoke: (c: string, a?: unknown) => Promise<unknown>) => {
  vi.stubGlobal('__TAURI__', {
    core: { invoke, convertFileSrc: (p: string, s: string) => `${s}://localhost/${p}` },
  })
  const client = desktop()
  if (client === null) throw new Error('no app')
  return client
}
const question = { id: 'a.b', version: 1, requestId: 'r', revision: 'v', input: undefined }

afterEach(() => vi.unstubAllGlobals())

describe('the desktop app as a client', () => {
  it('is not one in a browser', () => {
    expect(desktop()).toBeNull()
  })
  it('names an action and hands over no address', async () => {
    const invoke = vi.fn(async () => ({ status: 200, body: '{"value":1}', host: 'box' }))
    const said = await app(invoke).ask(question, AbortSignal.timeout(1000))
    expect(said).toEqual({ status: 200, body: { value: 1 } })
    expect(invoke).toHaveBeenCalledWith('act', { question })
  })
  it('learns where the box is from the box', async () => {
    const client = app(async () => ({ status: 200, body: '{}', host: 'box.example' }))
    expect(await client.reachable()).toBe(true)
    expect(client.host()).toBe('box.example')
  })
  it('a box that does not answer is out of reach', async () => {
    const client = app(() => Promise.reject('no route'))
    expect(await client.reachable()).toBe(false)
  })
  it('without a network says so, whatever its tunnel found', async () => {
    const client = app(async () => ({ status: 0, body: null, host: 'box', trouble: 'tunnel' }))
    const ask = () => client.ask(question, AbortSignal.timeout(1000))
    expect((await ask()).trouble).toBe('tunnel')
    vi.stubGlobal('navigator', { onLine: false })
    expect((await ask()).trouble).toBe('offline')
  })
  it('asks for what was kept by name, and may hear there is none', async () => {
    const invoke = vi.fn(async () => null)
    expect(await app(invoke).kept?.ask(question)).toBeNull()
    expect(invoke).toHaveBeenCalledWith('act', { question, kept: true })
  })
  it('gives up when told to', async () => {
    const stop = new AbortController()
    const asked = app(() => new Promise(() => {})).ask(question, stop.signal)
    stop.abort(new Error('enough'))
    await expect(asked).rejects.toThrow('enough')
  })
})
