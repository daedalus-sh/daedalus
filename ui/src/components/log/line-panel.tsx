import { Link } from '@tanstack/react-router'
import { Check, Copy, EyeOff, ListFilter, Search } from 'lucide-react'
import { type ReactNode, useMemo, useState } from 'react'
import { cn } from '../../lib/cn'
import { copyText } from '../../lib/copy-text'
import { num } from '../../lib/format'
import { ownerTo } from '../../lib/home'
import { fieldsOf, LEVELS } from '../../lib/log-format'
import {
  type LevelPick,
  type Pick1,
  partOf,
  pickOf,
  type Repeat,
  sayOf,
  secondsOf,
  type Told,
} from '../../lib/log-lines'
import type { LogSource } from '../../lib/log-source'
import { Face } from '../home/rows'
import { PANEL_TITLE, SidePanel } from '../parts'
import { useModules } from '../tab-status'
import { Button } from '../ui/button'
import { Facts } from '../viz'
import { useLines } from './read'
import { RecordText } from './record'
import { clockAt, momentAt, secondAt } from './times'
import type { LogOwner } from './who'

/** Values that differ from line to line: nothing to choose the others by. */
const OWN =
  /^(ts|time|timestamp|date|msg|message|err|error|ms|took|duration|path|RequestPath|id|caller)$/i

type Narrow = {
  onLevels: (levels: LevelPick[]) => void
  onPicks: (picks: Pick1[]) => void
  picks: readonly Pick1[]
  onFind: (find: string) => void
  onAround: (between: [number, number]) => void
}

const Said = ({ r }: { r: Told }) => (
  <p
    className={cn(
      'm-0 max-h-60 overflow-y-auto rounded-[10px] bg-raised px-3.5 py-3 font-mono text-note whitespace-pre-wrap [overflow-wrap:anywhere]',
      (r.level === 'error' || r.level === 'fatal') && 'bg-danger/10 text-danger-ink',
    )}
  >
    {r.say}
    {r.shortened && ' … (shortened)'}
  </p>
)

/** All of one line: what it says, its parts, the ones like it, and what stood around it. */
export function LinePanel({
  row,
  source,
  who,
  alike,
  onClose,
  onStep,
  onRepeat,
  ...go
}: Narrow & {
  row: Told
  /** The log it is from. */
  source: LogSource
  who: LogOwner
  /** How many like it are on the page. */
  alike: number
  onClose: () => void
  onStep: (by: 1 | -1) => void
  onRepeat: () => void
}) {
  const modules = useModules()
  const at = secondsOf(row.atNs)
  const to = ownerTo(who.owner, modules)
  const level = pickOf(row.level)
  const asked: [string, string, string | null][] =
    row.asked === null || row.fields.length > 0
      ? []
      : [
          ['asked with', row.asked.method, 'asked'],
          ['path', row.asked.path ?? '', null],
          ['answer', String(row.asked.status ?? ''), 'answer'],
          ['took', row.asked.took ?? '', null],
        ]
  const pick = (key: string, value: string, not: boolean) =>
    go.onPicks([...go.picks, { key, value, not }])
  return (
    <SidePanel
      title={who.name}
      face={<Face owner={who.owner} icon={who.icon} size={40} />}
      state={`${LEVELS[row.level].label}, ${momentAt(at)}`}
      onClose={onClose}
      onStep={onStep}
      actions={
        <>
          <Button onClick={() => go.onAround([Math.floor(at) - 60, Math.ceil(at) + 60])}>
            Lines around it
          </Button>
          <CopyButton text={row.line} />
          {to !== null && (
            <Button asChild variant="outline">
              <Link {...to}>{`Open ${who.owner?.name ?? who.name}`}</Link>
            </Button>
          )}
        </>
      }
    >
      <Said r={row} />
      <section>
        <h3 className={cn(PANEL_TITLE, 'mb-1.5')}>Parts of it</h3>
        <dl className="m-0">
          <Part k="level" v={LEVELS[row.level].label}>
            {level !== null && (
              <Tool label="Only this level" onClick={() => go.onLevels([level])}>
                <ListFilter />
              </Tool>
            )}
          </Part>
          {asked.map(([k, v, key]) => (
            <Part key={k} k={k} v={v}>
              {key === null ? (
                <CopyTool text={v} />
              ) : (
                <Tools
                  onOnly={() => pick(key, key === 'answer' ? `${v[0] ?? ''}xx` : v, false)}
                  onHide={() => pick(key, key === 'answer' ? `${v[0] ?? ''}xx` : v, true)}
                />
              )}
            </Part>
          ))}
          {row.fields.map(([k, v], i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: a line can hold the same part twice.
            <Part key={`${k} ${String(i)}`} k={k} v={v}>
              {OWN.test(k) ? (
                <CopyTool text={v} />
              ) : (
                <Tools onOnly={() => pick(k, v, false)} onHide={() => pick(k, v, true)} />
              )}
            </Part>
          ))}
        </dl>
      </section>
      <section>
        <h3 className={cn(PANEL_TITLE, 'mb-1.5')}>Repeats</h3>
        <div className="flex flex-wrap items-center justify-between gap-2 text-ui">
          <span>
            {alike > 1 ? `${num(alike)} like it on this page` : 'The only one on this page'}
          </span>
          <span className="flex gap-1">
            {alike > 1 && (
              <Button variant="ghost" size="sm" onClick={onRepeat}>
                See them together
              </Button>
            )}
            {partOf(row.say).length > 3 && (
              <Button variant="ghost" size="sm" onClick={() => go.onFind(findable(row))}>
                <Search />
                Find all
              </Button>
            )}
          </span>
        </div>
      </section>
      <Around row={row} source={source} name={who.name} />
      <details>
        <summary className="cursor-pointer text-muted-foreground text-ui hover:text-foreground">
          The whole line as it was written
        </summary>
        <RecordText raw={row.line} />
      </details>
    </SidePanel>
  )
}

/** Words that are in the line as it was written: a composed one shares only parts with it. */
function findable(row: Told): string {
  const part = partOf(row.say)
  if (row.line.includes(part)) return part
  return part
    .split(/\s+/)
    .reduce((a, b) => (row.line.includes(b) && b.length > a.length ? b : a), '')
}

/** The few lines before and after, from the same log, whatever the page is narrowed to. */
function Around({ row, source, name }: { row: Told; source: LogSource; name: string }) {
  const at = secondsOf(row.atNs)
  const ask = useMemo(
    () => ({
      source,
      window: '1h',
      filter: '',
      between: [Math.floor(at) - 120, Math.min(Math.ceil(at) + 5, now())] as [number, number],
    }),
    [source, at],
  )
  const { lines, state } = useLines(ask, false)
  const mine = lines.findIndex((l) => l.atNs === row.atNs)
  if (state === 'reading' && lines.length === 0)
    return <div aria-hidden="true" className="h-40 rounded-[10px] bg-raised opacity-50" />
  if (mine < 0) return null
  const near = lines.slice(Math.max(0, mine - 3), mine + 4).reverse()
  if (near.length < 2) return null
  return (
    <section>
      <h3 className={cn(PANEL_TITLE, 'mb-1.5')}>{`Around it, in ${name}`}</h3>
      <ol className="m-0 list-none p-0 font-mono text-axis">
        {near.map((l) => (
          <li
            key={l.id}
            className={cn(
              '-mx-2 flex gap-3 rounded-md px-2 py-0.5 text-muted-foreground',
              l.atNs === row.atNs && 'bg-raised text-foreground',
            )}
          >
            <time className="flex-none tabular-nums">{secondAt(secondsOf(l.atNs))}</time>
            <span className="min-w-0 truncate">
              {sayOf({ line: l.line, fields: fieldsOf(l.line) })}
            </span>
          </li>
        ))}
      </ol>
    </section>
  )
}
const now = () => Math.floor(Date.now() / 1000) - 3

/** A kind of line: how often in what is on the page, first and last. */
export function RepeatPanel({
  r,
  who,
  onClose,
  onStep,
  onFind,
}: {
  r: Repeat
  who: LogOwner
  onClose: () => void
  onStep: (by: 1 | -1) => void
  onFind: (find: string) => void
}) {
  return (
    <SidePanel
      title={who.name}
      face={<Face owner={who.owner} icon={who.icon} size={40} />}
      state={`${num(r.times)} times, ${LEVELS[r.row.level].label.toLowerCase()}`}
      onClose={onClose}
      onStep={onStep}
      actions={
        <>
          <Button onClick={() => onFind(findable(r.row))}>Show each one</Button>
          <CopyButton text={r.row.line} />
        </>
      }
    >
      <Said r={r.row} />
      <Facts
        list
        rows={[
          { k: 'First on this page', v: clockAt(r.first) },
          { k: 'Last', v: clockAt(r.last) },
        ]}
      />
      <details>
        <summary className="cursor-pointer text-muted-foreground text-ui hover:text-foreground">
          The whole line as it was written
        </summary>
        <RecordText raw={r.row.line} />
      </details>
    </SidePanel>
  )
}

function Part({ k, v, children }: { k: string; v: string; children: ReactNode }) {
  return (
    <div className="flex min-h-8 items-center gap-3 font-mono text-note">
      <dt className="w-24 flex-none truncate text-muted-foreground" title={k}>
        {k}
      </dt>
      <dd className="m-0 min-w-0 flex-1 truncate" title={v}>
        {v === '' ? '""' : v}
      </dd>
      <dd className="m-0 flex flex-none">{children}</dd>
    </div>
  )
}
const Tool = ({
  label,
  onClick,
  children,
}: {
  label: string
  onClick: () => void
  children: ReactNode
}) => (
  <Button variant="ghost" size="icon-sm" aria-label={label} title={label} onClick={onClick}>
    {children}
  </Button>
)
const Tools = ({ onOnly, onHide }: { onOnly: () => void; onHide: () => void }) => (
  <>
    <Tool label="Only these" onClick={onOnly}>
      <ListFilter />
    </Tool>
    <Tool label="Hide these" onClick={onHide}>
      <EyeOff />
    </Tool>
  </>
)

function useCopied(text: string): [boolean, () => void] {
  const [done, set] = useState<string | null>(null)
  return [
    done === text,
    () =>
      void copyText(text).then(
        () => set(text),
        () => set(null),
      ),
  ]
}
function CopyTool({ text }: { text: string }) {
  const [done, copy] = useCopied(text)
  return (
    <Tool label={done ? 'Copied' : 'Copy'} onClick={copy}>
      {done ? <Check /> : <Copy />}
    </Tool>
  )
}
function CopyButton({ text }: { text: string }) {
  const [done, copy] = useCopied(text)
  return (
    <Button variant="outline" onClick={copy}>
      {done ? <Check /> : <Copy />}
      {done ? 'Copied' : 'Copy'}
    </Button>
  )
}
