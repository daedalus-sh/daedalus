import type { LogNeighbour } from '../../../components/logs'
import { DASH } from '../../../lib/format'

/* ── shared ───────────────────────────────────────────────────────────── */

/**
 * The host reader behind Disks, Pools and Backups.
 *
 * A neighbour on exactly the three tabs that depend on it, for the reason
 * `LogNeighbour` exists: when a temperature stops changing or a scrub date
 * goes stale, this is the log that says whether the thing that reads them ran.
 */
export const SYSTEM_SNAPSHOT: LogNeighbour = {
  source: { unit: 'daedalus-system-snapshot.service' },
  label: 'Reading the disks',
  role: 'where these figures come from',
  note: 'Runs smartctl, zpool and zfs as root every ten minutes and publishes the result, because this dashboard is a container and none of those three can be run from one. One line per run with the counts. It fails silently from the reader’s side: a stale file shows yesterday’s temperatures as though they were now. Its failures also send mail; see fleet.monitoredJobs in stacks/daedalus.',
}

/**
 * The two readers behind Host and Memory.
 *
 * Same argument as `SYSTEM_SNAPSHOT`: every number on those two tabs comes
 * from one of these, and without their logs a gauge that had quietly stopped
 * moving looks exactly like a machine that had quietly gone idle.
 */
export const HOST_READERS: readonly LogNeighbour[] = [
  {
    source: { container: 'node-exporter' },
    label: 'The server’s figures',
    role: 'node-exporter: processor, memory, disks, heat',
    note: 'CPU, load, memory, pressure stall, filesystems, hwmon temperatures and the NIC counters. It runs on --network=host because it reads the real /proc, /sys and interfaces; a bridge namespace would show it the container’s. That is why this is one of the few containers here with a published port rather than a traefik-net address.',
  },
  {
    source: { unit: 'host-liveness-exporter.service' },
    label: 'Each container’s figures',
    role: 'host-liveness-exporter: what each one uses',
    note: 'A timer, not a daemon: every 60s it walks the rootless cgroup tree under user@1000.service that no packaged exporter can see, and writes the result as a textfile for node-exporter to serve. That 60s tick is also why the per-container numbers here are quantised, so a short rate window over them is reading the timer rather than the workload. A container that vanishes from these panels is usually this not having run.',
  },
]

/** Daedalus itself: the program that serves this page and runs its jobs. */
export const CONTROLLER: LogNeighbour = {
  source: { unit: 'daedalus-controller.service' },
  label: 'Daedalus',
  role: 'Daedalus’s own log',
  note: 'Check here when a page fails to load, a machine does not connect or a job does not start.',
}

/** Hours → a duration phrase (`36 h`, `12 days`, `2.3 years`). */
export function hours(h: number | null): string {
  if (h === null) return DASH
  if (h < 48) return `${String(h)} h`
  const years = h / 24 / 365
  return years >= 1 ? `${years.toFixed(1)} years` : `${String(Math.round(h / 24))} days`
}
