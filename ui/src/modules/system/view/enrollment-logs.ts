import type { LogNeighbour } from '../../../components/logs'

// Keep optional enrollment diagnostics folded. Each stream is only
// requested on expansion and the applied log registry gates every read.
export const ENROLLMENT: readonly LogNeighbour[] = [
  {
    source: { container: 'daedalus-vpn' },
    label: 'New computers, VPN',
    role: 'daedalus-vpn: lets a new phone or computer in',
    note: 'Check here if a phone or computer cannot join the VPN or a removed one still has a peer.',
  },
  {
    source: { unit: 'daedalus-vpn-key.service' },
    label: 'New computers, its key',
    role: 'what the VPN is changed with',
    note: 'Check here when the broker fails to start after a provider credential change.',
  },
  {
    source: { unit: 'avahi-daemon.service' },
    label: 'New computers, at home',
    role: 'Avahi: how one finds your home',
    note: 'Check for announcement conflicts if a new phone or computer cannot find your home on the LAN.',
  },
]
