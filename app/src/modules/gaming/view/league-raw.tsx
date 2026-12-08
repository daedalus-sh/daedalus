import { useState } from 'react'
import { Ago } from '../../../components/ago'
import { NUM_CELL } from '../../../components/modules/parts'
import {
  CELL_MONO,
  CELL_QUIET,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
} from '../../../components/table'
import { CAPTION, FOOT, MONO } from '../../../components/tokens'
import { Button } from '../../../components/ui/button'
import { Board, Chip } from '../../../components/viz'
import type { LeagueMachine } from '../../../core/league/read'
import { bytes, num } from '../../../lib/format'
import { fetchLeagueKeyFn } from '../../../server/league'

// Everything the agent pushed, by key: the raw view, for deciding later what
// the rest of the page (and the MCP tools to come) should read.

const PRE = `${MONO} m-0 max-h-[28rem] overflow-auto whitespace-pre rounded-md bg-muted/40 p-3 text-[0.72rem]`

export function JsonView({ value }: { value: unknown }) {
  return <pre className={PRE}>{JSON.stringify(value, null, 2)}</pre>
}

/** A body held back until asked for: some are hundreds of kilobytes. */
export function JsonFold({ label, value }: { label: string; value: unknown }) {
  const [open, setOpen] = useState(false)
  if (value === null || value === undefined) return null
  return (
    <div>
      <Button variant="ghost" size="sm" onClick={() => setOpen(!open)}>
        {open ? '▾' : '▸'} {label}
      </Button>
      {open && <JsonView value={value} />}
    </div>
  )
}

export function RawBoard({ m }: { m: LeagueMachine }) {
  const [shown, setShown] = useState<{
    kind: string
    key: string
    at: string
    body: unknown
  } | null>(null)
  const open = async (kind: string, key: string) => {
    if (shown?.kind === kind && shown.key === key) {
      setShown(null)
      return
    }
    const r = await fetchLeagueKeyFn({ data: { node: m.id, kind: kind as 'lcu', key } })
    if (r !== null) setShown({ kind, key, ...r })
  }
  return (
    <Board title="Everything the agent read" span={12} aside={`${String(m.keys.length)} keys`}>
      <table className={TABLE}>
        <thead>
          <tr className={TABLE_HEAD}>
            <th className="text-left">Source</th>
            <th className="text-left">Key</th>
            <th className={NUM_CELL}>Size</th>
            <th className={NUM_CELL}>Read</th>
          </tr>
        </thead>
        <tbody>
          {m.keys.map((k) => (
            <tr
              key={`${k.kind} ${k.key}`}
              className={`${TABLE_ROW_DENSE} cursor-pointer`}
              onClick={() => void open(k.kind, k.key)}
            >
              <td className={CELL_QUIET}>{k.kind}</td>
              <td className={CELL_MONO}>
                {k.key || '(client)'} {k.absent && <Chip>nothing there</Chip>}
              </td>
              <td className={NUM_CELL}>{bytes(k.bytes)}</td>
              <td className={NUM_CELL}>
                <Ago at={k.at} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {shown !== null && (
        <>
          <p className={CAPTION}>
            <span className={MONO}>{shown.key || '(client)'}</span> as read <Ago at={shown.at} />
          </p>
          <JsonView value={shown.body} />
        </>
      )}
      <p className={FOOT}>
        Every endpoint the agent reads, its newest answer. Click one to see it whole. The client is
        read on a schedule by phase (champion select and the live game every second, the rest every
        few seconds to minutes); a key is pushed when it changes, and again every five minutes.
      </p>
    </Board>
  )
}

export function StorageBoard({
  storage,
  policy,
}: {
  storage: { table: string; bytes: number; rows: number }[]
  policy: { frameGames: number; gamesKept: number }
}) {
  return (
    <Board title="What is kept" span={6}>
      <table className={TABLE}>
        <tbody>
          {storage.map((t) => (
            <tr key={t.table} className={TABLE_ROW_DENSE}>
              <td className={CELL_MONO}>{t.table}</td>
              <td className={NUM_CELL}>{num(t.rows)} rows</td>
              <td className={NUM_CELL}>{bytes(t.bytes)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className={CAPTION}>
        Second-by-second frames for the last {policy.frameGames} games; the record of the last{' '}
        {policy.gamesKept} games (end-of-game stats, match history record and timeline).
      </p>
    </Board>
  )
}
