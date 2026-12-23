import { ListFilter } from 'lucide-react'
import { type ReactNode, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react'
import { compact, num } from '../../lib/format'
import { canReadLogs, sum } from '../../lib/log-counts'
import { groupLogs } from '../../lib/log-format'
import {
  barsOf,
  folded,
  LEVEL_PICKS,
  type LevelPick,
  levelsOf,
  type Pick1,
  passes,
  repeats,
  told,
} from '../../lib/log-lines'
import { LOG_RANGES, type LogRange, type LogSource, type Stream } from '../../lib/log-source'
import { Segmented } from '../controls'
import { Find } from '../cut'
import { HAS_SESSION, InBrowser } from '../in-browser'
import { SidePanel } from '../parts'
import { Button } from '../ui/button'
import { Chosen, Key, Nothing, Waiting } from './bits'
import { Facets } from './facets'
import { LinePanel, RepeatPanel } from './line-panel'
import { Listed } from './lines'
import { useMarks } from './marks'
import { useCounts, useLines } from './read'
import { clockAt } from './times'
import { Volume } from './volume'
import { useWho } from './who'

/** What is looked at: how far back, for what, and how it is narrowed. */
export type Look = {
  range: LogRange
  find: string
  levels: readonly LevelPick[]
  between: readonly [number, number] | null
}
const NOTICE = 'm-0 rounded-2xl bg-raised px-4.5 py-3.5 text-muted-foreground text-ui'
/** Repeats are counted over at least this many lines, when there are as many. */
const ENOUGH = 1000

export type LogViewProps = {
  source: LogSource
  look: Look
  onLook: (look: Partial<Look>) => void
  live: boolean
  onLive: (live: boolean) => void
  /** To one of the logs in it; absent where the page is about this one. */
  onSource?: (source: Stream) => void
  /** Before the search field. */
  pick?: ReactNode
  /** After the ranges. */
  tools?: ReactNode
  /** The count of lines and errors, for the head of the page. */
  onSay?: (said: string) => void
}

/** The log of the whole home or of one thing: how much over the time, and the lines themselves. */
export function LogView(props: LogViewProps) {
  if (!HAS_SESSION)
    return (
      <InBrowser path={window.location.pathname + window.location.search}>
        Logs open in the browser.
      </InBrowser>
    )
  if (!canReadLogs()) return <p className={NOTICE}>This server does not have a log to read.</p>
  return <Reader {...props} />
}

function Reader({
  source,
  look,
  onLook,
  live,
  onLive,
  onSource,
  pick,
  tools,
  onSay,
}: LogViewProps) {
  const who = useWho()
  const [text, setText] = useState(look.find)
  const [picks, setPicks] = useState<Pick1[]>([])
  const [view, setView] = useState<'lines' | 'repeats'>('lines')
  const [open, setOpen] = useState<number | string | null>(null)
  const [choose, setChoose] = useState(false)

  // What is typed is looked for when the typing rests.
  useEffect(() => setText(look.find), [look.find])
  const find = useRef(onLook)
  find.current = onLook
  useEffect(() => {
    if (text === look.find) return
    const t = setTimeout(() => find.current({ find: text }), 350)
    return () => clearTimeout(t)
  }, [text, look.find])

  const at = JSON.stringify([source, look])
  const ask = useMemo(() => {
    const [s, l] = JSON.parse(at) as [LogSource, Look]
    return {
      source: s,
      window: l.range,
      filter: l.find,
      between: l.between as [number, number] | null,
      levels: levelsOf(l.levels),
    }
  }, [at])
  // The bars stay whole while a part of them is looked at, and so do the levels.
  const wide = useMemo(() => ({ ...ask, between: null, levels: [] }), [ask])
  const read = useLines(ask, live)
  const counts = useCounts(wide, live)
  const near = useCounts(ask.between === null ? wide : { ...ask, levels: [] }, false)

  const lines = useDeferredValue(read.lines)
  const rows = useMemo(() => groupLogs(lines).map(told).reverse(), [lines])
  const shown = useMemo(() => rows.filter((r) => passes(r, picks)), [rows, picks])
  const runs = useMemo(() => folded(shown), [shown])
  const kinds = useMemo(() => repeats(shown), [shown])
  const flat = view === 'lines' ? runs.map((r) => r.row.id) : kinds.map((k) => k.like)

  const { before, older } = read
  useEffect(() => {
    if (view === 'repeats' && before === 'some' && lines.length < ENOUGH) older()
  }, [view, before, older, lines.length])

  const known = near === null || near === 'failed' ? null : near
  const total =
    known === null
      ? null
      : look.levels.length === 0
        ? Object.values(known.levels).reduce((a, l) => a + sum(l), 0)
        : look.levels.reduce((a, l) => a + sum(known.levels[l]), 0)
  const errors = known === null ? null : sum(known.levels.error)
  const said =
    total === null
      ? null
      : `${compact(total)} ${total === 1 ? 'line' : 'lines'}${look.levels.length > 0 ? '' : errors === 0 ? ', no errors' : `, ${compact(errors)} ${errors === 1 ? 'error' : 'errors'}`}`
  const say = useRef(onSay)
  say.current = onSay
  useEffect(
    () => say.current?.(said ?? (near === 'failed' ? 'Newest lines' : 'Counting…')),
    [said, near],
  )

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'l' || e.metaKey || e.ctrlKey || e.altKey || !(e.target instanceof Element))
        return
      if (e.target.closest('input,textarea,select,[role=dialog],[role=listbox]') !== null) return
      onLive(!live)
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [live, onLive])

  const bars = useMemo(
    () => (counts === null || counts === 'failed' ? [] : barsOf(counts)),
    [counts],
  )
  const marks = useMarks(bars, source)

  const step = (by: 1 | -1) => {
    const next = flat[flat.indexOf(open as never) + by]
    if (next !== undefined) setOpen(next)
  }
  const narrowed =
    picks.length > 0 || look.levels.length > 0 || look.find !== '' || look.between !== null
  const clear = () => {
    setPicks([])
    setText('')
    onLook({ levels: [], find: '', between: null })
  }
  const facets = (
    <Facets
      counts={known}
      rows={rows}
      levels={look.levels}
      onLevels={(levels) => onLook({ levels })}
      source={source}
      {...(onSource === undefined ? {} : { onSource })}
      picks={picks}
      onPicks={setPicks}
    />
  )
  const go = {
    picks,
    onPicks: (p: Pick1[]) => {
      setPicks(p)
      setOpen(null)
    },
    onLevels: (levels: LevelPick[]) => {
      onLook({ levels })
      setOpen(null)
    },
    onFind: (words: string) => {
      onLook({ find: words })
      setView('lines')
      setOpen(null)
    },
    onAround: (between: [number, number]) => {
      setPicks([])
      setText('')
      onLive(false)
      onLook({ find: '', levels: [], between })
      setView('lines')
      setOpen(null)
    },
  }
  const row = typeof open === 'number' ? shown.find((r) => r.id === open) : undefined
  const kind = typeof open === 'string' ? kinds.find((k) => k.like === open) : undefined
  const longer = LOG_RANGES[LOG_RANGES.findIndex((r) => r.value === look.range) + 1]
  if (read.state === 'unlisted')
    return <p className={NOTICE}>The lines of this one are private and not shown here.</p>
  return (
    <div className="@container/log flex min-w-0 flex-col gap-6">
      <div className="flex flex-wrap items-center gap-2">
        {pick}
        <Find
          value={text}
          onChange={setText}
          label="Search the lines"
          className="w-auto min-w-44 flex-1 max-rail:w-auto"
        />
        <Button
          variant="outline"
          size="icon"
          aria-label="Filters"
          title="Filters"
          className="@min-[58rem]/log:hidden"
          onClick={() => setChoose(true)}
        >
          <ListFilter />
        </Button>
        <Segmented
          label="How far back"
          value={look.range}
          onChange={(range) => onLook({ range, between: null })}
          options={[...LOG_RANGES]}
          className="max-rail:w-full max-rail:flex-nowrap max-rail:[&>button]:flex-1 max-rail:[&>button]:px-1.5"
        />
        {tools}
      </div>
      {counts === null ? (
        <div aria-hidden="true" className="h-[7.25rem]" />
      ) : counts === 'failed' ? (
        <p className="m-0 text-muted-foreground text-ui">
          There is too much to count in this time. The newest lines are below; a shorter time or one
          log counts.
        </p>
      ) : (
        <Volume
          bars={bars}
          marks={marks}
          picked={look.between === null ? null : [look.between[0], look.between[1]]}
          onPick={(between) => {
            if (between !== null) onLive(false)
            onLook({ between })
          }}
        />
      )}
      <div className="grid grid-cols-[minmax(0,1fr)] gap-10 @min-[58rem]/log:grid-cols-[184px_minmax(0,1fr)]">
        <div className="@max-[58rem]/log:hidden">{facets}</div>
        <div className="min-w-0">
          <div className="mb-3 flex min-h-8 flex-wrap items-center gap-2">
            <Segmented
              label="Shown as"
              value={view}
              onChange={(v) => {
                setView(v)
                setOpen(null)
              }}
              options={[
                { value: 'lines', label: 'Lines' },
                { value: 'repeats', label: 'Repeats' },
              ]}
            />
            {look.between !== null && (
              <Chosen onDrop={() => onLook({ between: null })}>
                {`${clockAt(look.between[0])} to ${clockAt(look.between[1])}`}
              </Chosen>
            )}
            {look.levels.map((l) => (
              <Chosen key={l} onDrop={() => onLook({ levels: look.levels.filter((x) => x !== l) })}>
                {LEVEL_PICKS.find((x) => x.id === l)?.label}
              </Chosen>
            ))}
            {picks.map((p) => (
              <Chosen
                key={`${p.key} ${p.value} ${String(p.not)}`}
                onDrop={() => setPicks(picks.filter((x) => x !== p))}
              >
                {`${p.not ? 'Not ' : ''}${p.key === 'answer' || p.key === 'asked' ? '' : `${p.key} `}${p.value}`}
              </Chosen>
            ))}
            {picks.length + look.levels.length + (look.between === null ? 0 : 1) > 1 && (
              <Button variant="ghost" size="sm" onClick={clear}>
                Clear
              </Button>
            )}
            <span className="ml-auto text-muted-foreground text-note max-rail:hidden">
              {live ? (
                'New lines arrive on top'
              ) : (
                <>
                  <Key>J</Key> <Key>K</Key> move, <Key>L</Key> live
                </>
              )}
            </span>
          </div>
          {read.gap && (
            <p className="m-0 mb-2 text-muted-foreground text-note">
              Lines came faster than they could be shown: some are missing here.
            </p>
          )}
          {read.state === 'failed' ? (
            <p className="m-0 flex flex-wrap items-center gap-3 py-6 text-muted-foreground text-ui">
              The lines could not be read now.
              <Button variant="outline" size="sm" onClick={read.again}>
                Try again
              </Button>
            </p>
          ) : read.state === 'reading' && lines.length === 0 ? (
            <Waiting />
          ) : shown.length === 0 ? (
            <Nothing
              narrowed={narrowed}
              onClear={clear}
              longer={longer?.label}
              onLonger={() => longer !== undefined && onLook({ range: longer.value })}
            />
          ) : (
            <Listed
              runs={view === 'lines' ? runs : null}
              kinds={kinds}
              source={source}
              find={look.find}
              open={open}
              onOpen={(one) => setOpen((was) => (was === one ? null : one))}
              busy={read.state === 'reading'}
            />
          )}
          {lines.length > 0 && read.state !== 'failed' && (
            <p className="m-0 mt-3 flex items-center gap-3.5 text-muted-foreground text-note tabular-nums">
              {`${view === 'repeats' ? 'In the newest ' : ''}${num(picks.length > 0 ? shown.length : lines.length)}${total !== null && total > lines.length ? ` of ${compact(total)}` : ''} lines`}
              {before !== 'none' && (
                <Button variant="ghost" size="sm" disabled={before === 'reading'} onClick={older}>
                  {before === 'reading' ? 'Reading…' : 'Show older'}
                </Button>
              )}
            </p>
          )}
        </div>
      </div>
      {choose && (
        <SidePanel
          title="Filters"
          onClose={() => setChoose(false)}
          actions={<Button onClick={() => setChoose(false)}>Show the lines</Button>}
        >
          {facets}
        </SidePanel>
      )}
      {row !== undefined && (
        <LinePanel
          row={row}
          source={row.source ?? source}
          who={who(row.source ?? source)}
          alike={kinds.find((k) => k.like === row.like)?.times ?? 1}
          onClose={() => setOpen(null)}
          onStep={step}
          onRepeat={() => {
            setView('repeats')
            setOpen(row.like)
          }}
          {...go}
        />
      )}
      {kind !== undefined && (
        <RepeatPanel
          r={kind}
          who={who(kind.row.source ?? source)}
          onClose={() => setOpen(null)}
          onStep={step}
          onFind={go.onFind}
        />
      )}
    </div>
  )
}
