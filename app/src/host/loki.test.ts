import { describe, expect, it, vi } from 'vitest'
import { lokiEntries, lokiVector } from './loki'

const getJson = vi.hoisted(() => vi.fn())
vi.mock('../lib/http', () => ({ getJson }))
vi.mock('./env', () => ({ env: { get: () => 'http://unused.invalid' } }))

describe('required Loki reads', () => {
  const count = () => lokiVector('query', 'container', 'required')
  const entries = () => lokiEntries('query', 60, 5, { container: 'sample' })
  const success = (result: unknown[]) => ({ status: 'success', data: { result } })
  it('keeps successful empty results distinct from failures', async () => {
    getJson.mockResolvedValue(success([]))
    expect(await count()).toEqual([])
    expect(await entries()).toEqual([])
  })
  it('accepts a labelled count and stream', async () => {
    getJson.mockResolvedValueOnce(success([{ metric: { container: 'sample' }, value: [0, '4'] }]))
    expect(await count()).toEqual([{ label: 'sample', value: 4 }])
    const ms = Date.now() - 1000
    getJson.mockResolvedValueOnce(
      success([{ stream: { container: 'sample' }, values: [[`${ms}000000`, 'example']] }]),
    )
    const [row] = await entries()
    expect(row?.line).toBe('example')
    expect(row?.at).toBeCloseTo(ms, 2)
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
  it('refuses crossed, stale, oversized and partial reads before returning lines', async () => {
    const value = [`${Date.now() - 1000}000000`, 'example']
    const sample = { stream: { container: 'sample' }, values: [value] }
    for (const body of [
      success([sample, { stream: { container: 'matrix' }, values: [value] }]),
      success([{ values: [value] }]),
      success([{ ...sample, values: [['1000000', 'example']] }]),
      success([sample, { ...sample, values: Array(5).fill(value) }]),
      { ...success([sample]), warnings: ['partial'] },
    ]) {
      getJson.mockResolvedValueOnce(body)
      await expect(entries()).rejects.toThrow(/unknown/)
    }
    getJson.mockResolvedValueOnce({ ...success([]), warnings: ['partial'] })
    await expect(count()).rejects.toThrow(/unknown/)
  })
  it('preserves optional fallback on outage', async () => {
    getJson.mockResolvedValue(null)
    expect(await lokiVector('query', 'container')).toEqual([])
    expect(await lokiEntries('query')).toEqual([])
  })
})
