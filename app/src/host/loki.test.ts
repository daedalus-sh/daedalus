import { describe, expect, it, vi } from 'vitest'
import { lokiEntries, lokiVector } from './loki'

const getJson = vi.hoisted(() => vi.fn())
vi.mock('../lib/http', () => ({ getJson }))
vi.mock('./env', () => ({ env: { get: () => 'http://unused.invalid' } }))

describe('required Loki reads', () => {
  const count = () => lokiVector('query', 'container', 'required')
  const entries = () => lokiEntries('query', 60, 5, 'required')
  const success = (result: unknown[]) => ({ status: 'success', data: { result } })
  it('keeps successful empty results distinct from failures', async () => {
    getJson.mockResolvedValue(success([]))
    expect(await count()).toEqual([])
    expect(await entries()).toEqual([])
  })
  it('accepts a labelled count and stream', async () => {
    getJson.mockResolvedValueOnce(success([{ metric: { container: 'sample' }, value: [0, '4'] }]))
    expect(await count()).toEqual([{ label: 'sample', value: 4 }])
    getJson.mockResolvedValueOnce(success([{ values: [['1000000', 'example']] }]))
    expect(await entries()).toEqual([{ at: 1, line: 'example' }])
  })
  it.each([
    null,
    {},
    { status: 'error', data: { result: [] } },
    success([{}]),
    success([{ metric: { container: 'sample' }, value: [0, 'NaN'], values: [['bad', 'test']] }]),
  ])('refuses incomplete results %j', async (body) => {
    getJson.mockResolvedValue(body)
    await expect(count()).rejects.toThrow(/unknown/)
    await expect(entries()).rejects.toThrow(/unknown/)
  })
  it('preserves optional fallback on outage', async () => {
    getJson.mockResolvedValue(null)
    expect(await lokiVector('query', 'container')).toEqual([])
    expect(await lokiEntries('query')).toEqual([])
  })
})
