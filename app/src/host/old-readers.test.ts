// Phase 6.0 moved the tabs' metric and log reads to the controller
// (agent/queries, the ids `rust-inputs.json` names), and 6.0.5 removed the
// app's own copies. This keeps them removed.
//
// A Prometheus or Loki read is a call on the Ctx's `prom` or `loki` client.
// The files below are the only ones left making one, each for a consumer a
// later area moves (the MCP tools, the phone, the daily report, a version
// banner). A new reader fails here: read it in agent/queries instead and
// fill the field through the bridge. Moving one of these is the other way
// to change the list: delete its line.
//
// The Grafana frame route (`/api/grafana-embed`) and its signing key went
// with the log viewer's fallback. The viewer is the one way to read a log
// stream in a tab, so neither may come back.

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const SRC = 'src'

const READERS = [
  // errorSummary and recentAlerts: the phone's counts and alerts (6.9.6) and
  // MCP report_daily (6.8.4).
  'src/host/mcp/ops.ts',
  // appStatuses: apps.get at `both` (6.8.4) and the phone's app list (6.9.6).
  'src/lib/apps/metrics.ts',
  // loadHealth: the phone (6.9.6), report_daily (6.8.4) and the module pages'
  // probe dots (`modules.probe_health`, at `node`).
  'src/lib/dashboard/health.ts',
  // The relay's mail through loadAlerts: the phone (6.9.6) and report_daily.
  'src/lib/dashboard/mail-relay.ts',
  // The phone's machine report (6.9.6); the browser's is `machine.cpu.history`.
  'src/lib/dashboard/node-system.ts',
  // The phone's views (6.9.6); the disks also feed report_daily's storage.
  'src/modules/system/data/disks.ts',
  'src/modules/system/data/host.ts',
  'src/modules/system/data/memory.ts',
]

/** A read on the Ctx's clients, a line break allowed before the method. */
const READ =
  /\b(?:prom|loki)\s*\.\s*(?:vector|scalars?|matrix|series|bars|entries|latest|streams|streamsOrNull)\s*\(/

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return files(path)
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : []
  })
}

const sources = files(SRC).map((f) => ({ f, text: readFileSync(f, 'utf8') }))

describe('the readers 6.0 moved to the controller', () => {
  it('are read only where a later area still needs them', () => {
    const reading = sources
      .filter(({ f, text }) => f !== 'src/core/ctx.ts' && READ.test(text))
      .map(({ f }) => f)
      .sort()
    expect(reading).toEqual([...READERS].sort())
  })

  it('leave no frame route or signing key behind', () => {
    const back = sources
      .filter(({ text }) => /grafana-embed|GRAFANA_EMBED_KEY|grafanaLogsEmbed/.test(text))
      .map(({ f }) => f)
    expect(back).toEqual([])
  })
})
