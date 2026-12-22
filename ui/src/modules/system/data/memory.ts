import type { Hardware } from '../../../lib/dashboard/host-facts'

/* ── Memory ───────────────────────────────────────────────────────────── */

export type MemoryData = {
  metricsState?: 'pending' | 'available' | 'unavailable' | 'disabled'
  metricsAsOf?: number
  total: number | null
  used: number | null
  available: number | null
  cached: number | null
  dirty: number | null
  /**
   * ZFS's adaptive replacement cache, and the reason "used" looks high.
   *
   * ARC is charged to the kernel rather than to any process, so a box with
   * 64 GiB and 40 GiB of ARC reads as nearly full while having tens of
   * gigabytes it will hand back on demand. Without it the memory number is
   * unreadable.
   */
  arc: { size: number | null; max: number | null; min: number | null; hitRate: number | null }
  /** zram is this box's only swap — bytes in it are pressure that happened. */
  zram: { used: number | null; total: number | null }
  topMemory: { label: string; value: number }[]
  /** Containers with a cgroup cap, and what it is. */
  capped: { name: string; limitBytes: number; usageBytes: number | null }[]
  uncapped: number | null
  /**
   * Kept alongside the named list because it is the only way to tell "none,
   * ever" from "prometheus unreachable": the filtered topk answers [] to both,
   * while this sum answers 0 to one and null to the other.
   */
  oomKills: number | null
  /**
   * Containers the kernel has actually killed, named, worst first.
   *
   * Only the ones with a non-zero counter: this is the one number that means a
   * cap is genuinely too tight (usage-at-limit is normal for page-cache-heavy
   * apps), and a roster of zeros for every container would bury the signal it
   * exists to carry. Empty means it has never happened — a fact, not missing
   * data. No restart column next to it: the cgroup exporter keeps no restart
   * count, and rootless containers have no start-time series to derive one from.
   */
  oomKilled: { label: string; value: number }[]
  /**
   * What is physically in the slots.
   *
   * Prometheus can say how many bytes there are; only SMBIOS can say that
   * they arrive as, say, two 32 GB DDR4 modules with two slots left over —
   * which is the fact an upgrade decision turns on.
   */
  modules: Hardware['memory']
}
