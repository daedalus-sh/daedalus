import { join } from 'node:path'
import {
  arrayOf,
  bool,
  literal,
  nullable,
  num,
  obj,
  optional,
  recordOf,
  str,
} from '../../../lib/contract/decode'
import { vpnEgress } from '../../../lib/contract/vpn-egress'
import { env } from '../../env'
import { readSnapshot } from '../snapshot'

// /export/publishing.json — the publish registry as platform/publishing.nix
// declares it: the FULL per-webApp record, the taken-hostname list for the
// live collision check, the reserved labels (fleet.reservedLabels), direct
// ingress, and the VPN egress map
// (fleet.vpnEgress, with each tunnel's tenants added by
// nix/stacks/daedalus/daedalus.nix from declared namespace ownership).

const ns = optional(nullable(str), null)

type WebAppRecord = {
  hostname: string
  port: number | null
  serviceName: string | null
  serviceUrl: string | null
  exposeRemotely: boolean
  auth: 'none' | 'oidc'
  healthPath: string | null
  isolated: boolean
}

export type PublishingFacts = {
  webApps: Record<string, WebAppRecord>
  takenHostnames: string[]
  /** Labels under the domain no app may take (fleet.reservedLabels), each with why. */
  reservedLabels: Record<string, string>
  directIngress: { name: string; port: number; proto: string; note: string }[]
  services?: Record<string, { host: string; port: number }>
  vpnEgress: ReturnType<typeof vpnEgress>[]
}

const shape = obj({
  webApps: recordOf(
    obj({
      hostname: str,
      port: optional(nullable(num), null),
      serviceName: ns,
      serviceUrl: ns,
      exposeRemotely: optional(bool, false),
      auth: optional(literal('none', 'oidc'), 'none'),
      healthPath: ns,
      isolated: optional(bool, false),
    }),
  ),
  takenHostnames: optional(arrayOf(str), []),
  reservedLabels: optional(recordOf(str), {}),
  directIngress: optional(
    arrayOf(obj({ name: str, port: num, proto: str, note: optional(str, '') })),
    [],
  ),
  services: optional(recordOf(obj({ host: str, port: num })), {}),
  vpnEgress: optional(arrayOf(vpnEgress), []),
})

const EMPTY: PublishingFacts = {
  webApps: {},
  takenHostnames: [],
  reservedLabels: {},
  directIngress: [],
  vpnEgress: [],
}

export async function publishingFacts(): Promise<PublishingFacts> {
  const r = await readSnapshot({
    path: join(env.get('EXPORT_DIR'), 'publishing.json'),
    decoder: shape,
    fallback: EMPTY,
    acceptVersions: [1],
  })
  return r.data
}
