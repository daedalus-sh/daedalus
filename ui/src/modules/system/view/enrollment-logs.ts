import type { LogNeighbour } from '../../../components/logs'

// Keep optional enrollment diagnostics folded. Each stream is only
// requested on expansion and the applied log registry gates every read.
export const ENROLLMENT: readonly LogNeighbour[] = [
  {
    source: { container: 'daedalus-vpn' },
    label: 'New devices, VPN',
    role: 'daedalus-vpn: lets a new device in',
    note: 'Check here if a device cannot join the VPN or a removed device still has a peer.',
  },
  {
    source: { unit: 'daedalus-vpn-key.service' },
    label: 'New devices, its key',
    role: 'what the VPN is changed with',
    note: 'Check here when the broker fails to start after a provider credential change.',
  },
  {
    source: { unit: 'avahi-daemon.service' },
    label: 'New devices, at home',
    role: 'Avahi: how one finds the server',
    note: 'Check for announcement conflicts if a new device cannot find the controller on the LAN.',
  },
]
