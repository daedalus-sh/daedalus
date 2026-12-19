import { afterEach, expect, it, vi } from 'vitest'
import { confirmEnroll, type EnrollDeps, redeemEnroll, releaseTunnel } from './enroll'
import { checkPhone, enrollmentOwner } from './legacy-enrollment'
import { addPhone, type PairDeps, redeemPair, sweepTickets } from './pair'

const call = vi.hoisted(() => vi.fn())
vi.mock('../core/ctx', () => ({ makeCtx: async () => ({ controller: { call } }) }))
afterEach(() => {
  vi.unstubAllEnvs()
  call.mockReset()
})

it('refuses before a VPN effect, including sweep and release', async () => {
  const seen: string[] = []
  const store = {
    legacy: async <T>(op: string, paused: T) => {
      seen.push(op)
      return paused
    },
  }
  const mac = { store } as unknown as EnrollDeps
  const phone = { store } as unknown as PairDeps
  expect((await confirmEnroll(mac, { token: '', actor: '' })).ok).toBe(false)
  expect((await redeemEnroll(mac, {})).status).toBe(503)
  expect(await releaseTunnel(mac, '')).toBe(false)
  expect((await addPhone(phone, { actor: '' })).ok).toBe(false)
  expect((await redeemPair(phone, {})).status).toBe(503)
  expect(await sweepTickets(phone)).toBe(0)
  expect(seen).toEqual(['confirm', 'redeem', 'release', 'offer', 'pair', 'sweep'])
})
it('fails closed on unavailable controller, unknown mode or denial', async () => {
  vi.stubEnv('DAEDALUS_ENROLLMENT_OWNER', 'other')
  expect(enrollmentOwner()).toBe('paused')
  vi.stubEnv('DAEDALUS_ENROLLMENT_OWNER', 'rust')
  expect(enrollmentOwner()).toBe('rust')
  call
    .mockRejectedValueOnce(new Error())
    .mockResolvedValueOnce({ allowed: false })
    .mockResolvedValueOnce({ allowed: true })
  for (const expected of [false, false, true])
    expect(await checkPhone('id', 'digest')).toBe(expected)
  expect(call).toHaveBeenLastCalledWith('enrollment.phone', { id: 'id', digest: 'digest' })
})
