import { beforeEach, expect, it, vi } from 'vitest'
import { getJson } from '../../../lib/http'
import { servedHosts } from './dns-zone'

vi.mock('../../../lib/http', () => ({ getJson: vi.fn() }))
beforeEach(() => {
  vi.mocked(getJson).mockReset()
})

it('requires both tables before reporting unserved hosts', async () => {
  for (const [http, tcp] of [
    [null, []],
    [[], null],
    [null, null],
    [[], [{}]],
  ]) {
    vi.mocked(getJson).mockResolvedValueOnce(http).mockResolvedValueOnce(tcp)
    expect(await servedHosts()).toBeNull()
  }
})

it('combines HTTP aliases and TCP names once', async () => {
  vi.mocked(getJson)
    .mockResolvedValueOnce([{ rule: 'Host(`a.example`) || Host(`b.example`)' }])
    .mockResolvedValueOnce([{ rule: 'HostSNI(`db.example`)' }])
  expect(await servedHosts()).toEqual(new Set(['a.example', 'b.example', 'db.example']))
  expect(getJson).toHaveBeenCalledTimes(2)
})
