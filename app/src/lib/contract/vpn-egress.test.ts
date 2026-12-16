import { expect, it } from 'vitest'
import { DecodeError, num, obj } from './decode'
import { controlOrigin, tenantTunnel, vpnEgress } from './vpn-egress'

const base = { container: 'exit-a', exporter: 'exporter-a', job: 'job', tenants: ['worker'] }
const endpoint = { version: 2, transport: 'bridge', host: 'exit-a', port: 8000 }
const legacy = { ...base, controlPort: 8100 }
const dual = { ...legacy, controlEndpoint: endpoint }
const origin = (input: unknown) =>
  controlOrigin(vpnEgress(input, 'exit'), 'http://host.containers.internal')

it('keeps the old reader working until both consumers move, including rollback', () => {
  const old = obj({ controlPort: num })
  expect(old(dual, 'exit')).toEqual(old(legacy, 'exit'))
  expect(origin(legacy)).toBe('http://host.containers.internal:8100')
  expect(origin(dual)).toBe('http://exit-a:8000')
  expect(origin({ ...base, controlEndpoint: endpoint })).toBe(origin(dual))
  expect(vpnEgress(dual, 'exit').tenants).toEqual(['worker'])
  expect(origin(legacy)).toBe('http://host.containers.internal:8100')
})
it('refuses an invalid endpoint even when the legacy port remains', () => {
  for (const patch of [
    { version: 3 },
    { transport: 'other' },
    { host: 'exit-b' },
    { port: 8001 },
  ]) {
    expect(() => origin({ ...dual, controlEndpoint: { ...endpoint, ...patch } })).toThrow(
      DecodeError,
    )
  }
  expect(() =>
    origin({ ...dual, container: 'bad/name', controlEndpoint: { ...endpoint, host: 'bad/name' } }),
  ).toThrow(DecodeError)
  for (const controlPort of [0, -1, 65536, 1.5, null, undefined]) {
    expect(() => origin({ ...base, controlPort })).toThrow(DecodeError)
  }
})

it('uses the tenant owner for both the control API and the status series', () => {
  const a = vpnEgress(dual, 'a')
  const b = vpnEgress({ ...legacy, container: 'other', tenants: ['other'] }, 'b')
  const lookup = (id: string) => tenantTunnel([b, a], id, 'http://host')
  expect(lookup('worker')).toEqual({
    job: 'job',
    origin: 'http://exit-a:8000',
    status: 'gluetun_vpn_status{job="job"}',
  })
  expect(lookup('other')?.origin).toBe('http://host:8100')
  expect(lookup('missing')).toBeNull()
  expect(tenantTunnel([a, a], 'worker', 'http://host')).toBeNull()
})
