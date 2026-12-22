import type { SmartDisk } from '../../../lib/dashboard/host-facts'

/* ── Disks ────────────────────────────────────────────────────────────── */

export type DisksData = {
  metricsState?: 'pending' | 'available' | 'unavailable' | 'disabled'
  metricsAsOf?: number
  disks: SmartDisk[]
  /** Per device, from node_exporter — SMART says nothing about throughput. */
  io: {
    device: string
    readBytes: number | null
    writtenBytes: number | null
    utilPct: number | null
  }[]
  /** Whether smartd.service is active, so a silent scheduler is visible. Null when unread. */
  smartdActive: boolean | null
}
