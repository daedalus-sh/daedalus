import { defineViews } from '../../../lib/modules/tabs'
import type { Tabs } from '../data'
import { manifest } from '../manifest'

// The Monitoring pages — a tab per watcher (why: ../data/index.ts).
//
// Each tab is laid out like every other service page: the service head
// (artwork, version, verdict, what this watcher is FOR, the link), then the
// boards — leading with the gap rather than the total — the changelog and
// the log.

// Every tab is drawn by its watcher's own page (D19), beside its module:
// alerts and metrics by nix/modules/monitoring/page/, probes by gatus's,
// logs by logging's, jobs by healthchecks'.
export const views = defineViews<
  typeof manifest,
  Tabs,
  'alerts' | 'probes' | 'metrics' | 'logs' | 'jobs'
>(manifest, {}, ['alerts', 'probes', 'metrics', 'logs', 'jobs'])
