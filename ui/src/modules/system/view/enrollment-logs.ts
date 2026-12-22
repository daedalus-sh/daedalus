import type { LogNeighbour } from '../../../components/logs'

// Keep optional enrollment diagnostics folded. Each stream is only
// requested on expansion and the applied log registry gates every read.
export const ENROLLMENT: readonly LogNeighbour[] = [
  {
    source: { unit: 'daedalus-authority-bootstrap.service' },
    label: 'Enrollment authority',
    role: 'initial setup',
    note: 'Check here if the host could not verify the controller identity or save the first authority record.',
  },
  {
    source: { unit: 'daedalus-authority-advance.service' },
    label: 'Enrollment recovery',
    role: 'invalidate old invitations',
    note: 'Before a restore, verify that the host advanced its recovery generation while the controller was stopped.',
  },
  {
    source: { units: 'daedalus-enrollment-(stage|activate|abort|return)\\.service' },
    label: 'Enrollment handoff',
    role: 'change the enrollment writer',
    note: 'After the controller returns, check the staging, activation, abort and return results from the maintenance window.',
  },
  {
    source: { container: 'daedalus-vpn' },
    label: 'VPN broker',
    role: 'enrollment peer changes',
    note: 'Check here if a device cannot join the VPN or a removed device still has a peer.',
  },
  {
    source: { unit: 'daedalus-vpn-key.service' },
    label: 'VPN broker binding',
    role: 'prepare provider access',
    note: 'Check here when the broker fails to start after a provider credential change.',
  },
  {
    source: { unit: 'avahi-daemon.service' },
    label: 'Avahi',
    role: 'LAN enrollment discovery',
    note: 'Check for announcement conflicts if a new device cannot find the controller on the LAN.',
  },
]
