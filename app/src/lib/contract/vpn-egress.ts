import { arrayOf, bool, DecodeError, int, literal, obj, optional, str } from './decode'

// The publishing envelope stays at v1. During rollout the old reader sees
// controlPort and ignores the additive, independently versioned endpoint.
const bridge = obj({ version: int, transport: literal('bridge'), host: str, port: int })
const row = obj({
  container: str,
  exporter: str,
  job: str,
  controlPort: optional(int, null),
  controlEndpoint: optional(bridge, null),
  subject: optional(str, ''),
  provider: optional(str, ''),
  keyExpiry: optional(str, ''),
  runbook: optional(str, ''),
  portForwarding: optional(bool, false),
  tenants: optional(arrayOf(str), []),
})

type Control = { via: 'host'; port: number } | { via: 'bridge'; host: string }

export function vpnEgress(raw: unknown, path: string) {
  const { controlPort, controlEndpoint, ...rest } = row(raw, path)
  let control: Control
  if (controlPort !== null && (controlPort < 1 || controlPort > 65535)) {
    throw new DecodeError(`${path}.controlPort`, 'expected a TCP port')
  }
  if (controlEndpoint !== null) {
    // Only the owner on its standard control port. Never accept arbitrary
    // URLs or silently switch to the legacy route on a bad v2 declaration.
    const { version, host, port } = controlEndpoint
    if (
      version !== 2 ||
      host !== rest.container ||
      !/^[a-z][a-z0-9-]{0,62}$/.test(host) ||
      port !== 8000
    ) {
      throw new DecodeError(`${path}.controlEndpoint`, 'expected the v2 VPN owner on port 8000')
    }
    control = { via: 'bridge', host }
  } else {
    if (controlPort === null) throw new DecodeError(path, 'missing VPN control endpoint')
    control = { via: 'host', port: controlPort }
  }
  return { ...rest, control }
}

export function controlOrigin(
  { control }: ReturnType<typeof vpnEgress>,
  hostOrigin: string,
): string {
  return control.via === 'bridge'
    ? `http://${control.host}:8000`
    : `${hostOrigin}:${String(control.port)}`
}

/** A missing or ambiguous tenant has no usable control or metrics source. */
export function tenantTunnel(
  exits: ReturnType<typeof vpnEgress>[],
  tenant: string,
  hostOrigin: string,
) {
  return tunnelOf(exits, [tenant], hostOrigin)
}

/**
 * The one exit any of these containers rides: a tab's tunnel, found from the
 * containers of the modules on it rather than from a container it names. None,
 * or two exits between them, has no usable control or metrics source.
 */
export function tunnelOf(
  exits: ReturnType<typeof vpnEgress>[],
  containers: readonly string[],
  hostOrigin: string,
) {
  const matches = exits.filter((exit) => exit.tenants.some((t) => containers.includes(t)))
  const owner = matches[0]
  if (!owner || matches.length !== 1) return null
  return {
    job: owner.job,
    origin: controlOrigin(owner, hostOrigin),
    status: `gluetun_vpn_status{job=${JSON.stringify(owner.job)}}`,
  }
}
