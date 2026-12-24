import { Ago } from '@daedalus/ui/components/ago'
import { Chevron } from '@daedalus/ui/components/image-row'
import { NUM_CELL } from '@daedalus/ui/components/modules/parts'
import {
  CELL_MONO,
  CELL_NAME,
  TABLE,
  TABLE_ROW_DENSE,
  TR_OPENS,
} from '@daedalus/ui/components/table'
import { CAPTION, FOOT, MONO } from '@daedalus/ui/components/tokens'
import { Button } from '@daedalus/ui/components/ui/button'
import { Board, Chip } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { bytes, num } from '@daedalus/ui/lib/format'
import { useState } from 'react'
import type { LeagueKey, LeagueMachine } from './read'
import { fetchLeagueKeyFn } from './server'

// Everything the agent pushed, by key, grouped by what it is about: the raw
// view, for deciding later what the rest of the page (and the MCP tools to
// come) should read. What is kept, and for how long, is its footer.

const PRE = `${MONO} m-0 max-h-[28rem] overflow-auto whitespace-pre rounded-md bg-muted/40 p-3 text-note`

export function JsonView({ value }: { value: unknown }) {
  return <pre className={PRE}>{JSON.stringify(value, null, 2)}</pre>
}

/** A body held back until asked for: some are hundreds of kilobytes. */
export function JsonFold({ label, value }: { label: string; value: unknown }) {
  const [open, setOpen] = useState(false)
  if (value === null || value === undefined) return null
  return (
    <div className={open ? 'basis-full' : undefined}>
      <Button variant="ghost" size="sm" onClick={() => setOpen(!open)}>
        <Chevron open={open} className="mr-0" /> {label}
      </Button>
      {open && <JsonView value={value} />}
    </div>
  )
}

/** The groups, in the order they are listed; the first match wins. */
const GROUPS: { name: string; test: (k: LeagueKey) => boolean }[] = [
  { name: 'The game', test: (k) => k.kind === 'live' },
  {
    name: 'Account',
    test: (k) =>
      /^\/(lol-summoner|lol-chat|lol-honor|lol-champion-mastery|lol-challenges|lol-champions|riotclient\/region)/.test(
        k.key,
      ),
  },
  { name: 'Ranked', test: (k) => k.key.startsWith('/lol-ranked') },
  {
    name: 'Lobby, queue and champion select',
    test: (k) =>
      /^\/(lol-gameflow|lol-lobby|lol-matchmaking|lol-champ-select|lol-pre-end-of-game|lol-end-of-game)/.test(
        k.key,
      ),
  },
  { name: 'Match history', test: (k) => k.key.startsWith('/lol-match-history') },
  { name: 'Client and settings', test: () => true },
]

export function RawBoard({
  m,
  storage,
  policy,
}: {
  m: LeagueMachine
  storage: { table: string; bytes: number; rows: number }[]
  policy: { frameGames: number }
}) {
  const [group, setGroup] = useState<string | null>(null)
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
  const grouped = GROUPS.map((g) => ({ name: g.name, keys: [] as LeagueKey[] }))
  for (const k of m.keys) {
    const i = GROUPS.findIndex((g) => g.test(k))
    grouped[i]?.keys.push(k)
  }
  const kept = storage.reduce((t, s) => t + s.bytes, 0)
  return (
    <Board
      title="All it reads"
      span={12}
      aside={`${num(m.keys.length)} ${m.keys.length === 1 ? 'reading' : 'readings'}`}
    >
      <table className={TABLE}>
        <tbody>
          {grouped
            .filter((g) => g.keys.length > 0)
            .map((g) => {
              const isOpen = group === g.name
              const newest = g.keys.reduce((x, k) => (k.at > x ? k.at : x), '')
              return [
                <tr
                  key={g.name}
                  className={cn(TABLE_ROW_DENSE, TR_OPENS)}
                  onClick={() => setGroup(isOpen ? null : g.name)}
                >
                  <td className={CELL_NAME}>
                    <button
                      type="button"
                      aria-expanded={isOpen}
                      className="flex min-h-7 cursor-pointer items-center border-0 bg-transparent p-0 text-left text-inherit"
                    >
                      <Chevron open={isOpen} />
                      {g.name}
                    </button>
                  </td>
                  <td className={NUM_CELL}>{num(g.keys.length)}</td>
                  <td className={NUM_CELL}>{bytes(g.keys.reduce((t, k) => t + k.bytes, 0))}</td>
                  <td className={NUM_CELL}>{newest === '' ? '—' : <Ago at={newest} />}</td>
                </tr>,
                ...(isOpen
                  ? g.keys.map((k) => {
                      const on = shown?.kind === k.kind && shown.key === k.key
                      return [
                        <tr
                          key={`${k.kind} ${k.key}`}
                          className={cn(TABLE_ROW_DENSE, TR_OPENS)}
                          onClick={() => void open(k.kind, k.key)}
                        >
                          <td className={cn(CELL_MONO, 'max-w-0 truncate pl-6')} title={k.key}>
                            <button
                              type="button"
                              aria-expanded={on}
                              className="block max-w-full cursor-pointer truncate border-0 bg-transparent p-0 text-left text-inherit"
                            >
                              {k.key || 'The client itself'}{' '}
                              {k.absent && <Chip>Nothing there</Chip>}
                            </button>
                          </td>
                          <td />
                          <td className={NUM_CELL}>{bytes(k.bytes)}</td>
                          <td className={NUM_CELL}>
                            <Ago at={k.at} />
                          </td>
                        </tr>,
                        on && shown !== null ? (
                          <tr key={`${k.kind} ${k.key} body`}>
                            <td colSpan={4} className="pb-3">
                              <JsonView value={shown.body} />
                            </td>
                          </tr>
                        ) : null,
                      ]
                    })
                  : []),
              ]
            })}
        </tbody>
      </table>
      <p className={CAPTION}>
        The client is read by phase: champion select and the game every second, the rest every few
        seconds to minutes. A reading is sent when it changes, and again every five minutes.
      </p>
      <p className={FOOT}>
        Kept: every game&apos;s record, and the last {num(policy.frameGames)} second by second:{' '}
        {bytes(kept)} in the database, across{' '}
        {storage.map((s) => `${s.table} (${num(s.rows)} rows)`).join(', ')}.
      </p>
    </Board>
  )
}
