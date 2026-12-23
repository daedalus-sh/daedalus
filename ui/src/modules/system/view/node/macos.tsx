import { BoardGrid } from '../../../../components/viz'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { num } from '../../../../lib/format'
import type { Tone } from '../../../../lib/tone'
import {
  AppleShipsBoard,
  InstalledLatelyBoard,
  Panel,
  Panel2,
  ThisMacRunsBoard,
} from './macos-boards'

/* ── macOS ────────────────────────────────────────────────────────────── */

/**
 * What macOS a Mac runs, what Apple has shipped since, and what its own Software Update
 * offers. Its firmware moves with macOS. Nothing here installs anything: that is done at the Mac.
 */
export function NodeMacosView({ d }: { d: NodeSystemData }) {
  const f = nodeMacosFacts({ d })
  if (f === null) return null

  return (
    <BoardGrid>
      <ThisMacRunsBoard f={f} />

      <AppleShipsBoard f={f} />

      <Panel f={f} />

      <Panel2 f={f} />

      <InstalledLatelyBoard f={f} />
    </BoardGrid>
  )
}

/** What the page's boards read. */
function nodeMacosFacts({ d }: { d: NodeSystemData }) {
  const { node, status } = d
  const t = d.telemetry
  const m = d.macos
  if (t === null || status === null) return null
  const u = t.updates
  const pending = u?.pending ?? []
  const newest = m?.line[0] ?? null
  const behind = m?.line.length ?? 0
  const verdict: { tone: Tone; label: string } =
    m === null || m.error !== null
      ? { tone: 'muted', label: 'not checked' }
      : behind === 0 && m.next === null
        ? { tone: 'ok', label: 'newest' }
        : behind === 0
          ? { tone: 'info', label: `${m.next?.name ?? 'next major'} is out` }
          : { tone: behind >= 3 ? 'bad' : 'warn', label: `${num(behind)} behind` }
  // The history also holds XProtect and Safari; the OS's own line is what dates the Mac.
  const lastInstalled = u?.installed.find((x) => /^macOS/i.test(x.title)) ?? null
  return { d, node, status, t, m, u, pending, newest, behind, verdict, lastInstalled }
}

export type NodeMacosFacts = NonNullable<ReturnType<typeof nodeMacosFacts>>
