import { KeyRound } from 'lucide-react'
import type { ReactNode } from 'react'
import { useCut } from '../../../components/cut'
import { Face } from '../../../components/home/rows'
import { IconTile } from '../../../components/icon-tile'
import { useAddress } from '../../../components/server/addresses'
import { Chip, Dot, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { compact, DASH, daysAgo, ms, num } from '../../../lib/format'
import type { LitellmData } from '../data/litellm'
import {
  CELL_NAME,
  CELL_QUIET,
  PHONE_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
  toolsOf,
} from './shared'

// Who asks LiteLLM: one row for each key, the busiest first.

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.3fr)_minmax(0,1.7fr)_5rem_4rem_6rem_5rem_6rem]',
  '@max-[60rem]/table:grid-cols-[minmax(0,1fr)_minmax(0,1.3fr)_5rem_4rem_5rem]',
  '@max-[38rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)
const WIDE = '@max-[60rem]/table:hidden'
const MID = '@max-[38rem]/table:hidden'
const NUM = cn(CELL_QUIET, 'text-right')

type Caller = LitellmData['callers'][number]

/** Names the ledger gives that nobody chose. */
const CALLED: Record<string, string> = {
  claude: 'Claude',
  'claude-code': 'Claude Code',
  'health check': 'LiteLLM, testing itself',
  'master key': 'The main key',
  'open-webui': 'Chat',
}

/** What it asked for: the models by their published names, and the tools by where they come from. */
function askedFor(c: Caller): { short: string; all: string } {
  const tools = new Set<string>()
  const models: string[] = []
  for (const m of c.models) {
    const tool = /^MCP: ([^-]+)-/.exec(m)?.[1]
    if (tool !== undefined) tools.add(tool)
    else if (!m.startsWith('MCP:')) models.push(m.split('/').pop() ?? m)
  }
  const some = (of: string[]) =>
    of.length <= 3 ? of.join(', ') : `${of[0] ?? ''} and ${num(of.length - 1)} more`
  const names = [...tools].map(toolsOf)
  return {
    short: [
      models.length > 0 ? some(models) : null,
      names.length > 0 ? `${models.length > 0 ? 'tools' : 'Tools'} of ${some(names)}` : null,
    ]
      .filter((x) => x !== null)
      .join(', '),
    all: c.models.join(', '),
  }
}

export function WhoAsks({
  data,
  most,
  aside,
}: {
  data: LitellmData
  most: number
  aside?: ReactNode
}) {
  const { shown, more } = useCut(data.callers, most)
  const today = data.daily.at(-1)?.date ?? ''
  const r = data.rejected
  return (
    <Section title="Who asks" aside={aside} className="mt-11">
      <ul className={TABLE} aria-label="Who asks">
        {data.callers.length > 0 && (
          <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
            <span>Who</span>
            <span className={MID}>For</span>
            <span className="text-right">Requests</span>
            <span className={cn(MID, 'text-right')}>Tokens</span>
            <span className={cn(WIDE, 'text-right')}>Usually takes</span>
            <span className={cn(MID, 'text-right')}>Failed</span>
            <span className={cn(WIDE, 'text-right')}>Last time</span>
          </li>
        )}
        {data.callers.length === 0 ? (
          <li className={TABLE_EMPTY}>Nobody asked in these days</li>
        ) : (
          shown.map((c) => <CallerRow key={c.name} c={c} today={today} />)
        )}
      </ul>
      {more}
      {r.keys > 0 && (
        <p className="m-0 mt-3 text-pretty text-muted-foreground text-ui">
          {`${num(r.requests)} more ${r.requests === 1 ? 'request was' : 'requests were'} refused, from ${
            r.keys === 1 ? 'a key' : `${num(r.keys)} keys`
          } that never got an answer. The last one came ${ago(r.last, today).toLowerCase()}. `}
          {r.live === 0
            ? 'No such key exists any more.'
            : r.keys === 1
              ? 'The key still exists, so something is set up wrong.'
              : `${num(r.live)} of them still ${r.live === 1 ? 'exists' : 'exist'}, so something is set up wrong.`}
        </p>
      )}
      <p className="explain">
        Each one has a key of its own, and LiteLLM counts by key. A key without a name shows as its
        code; one that was taken away says so. A key that is refused never reaches a model, so it
        has no tokens.
      </p>
    </Section>
  )
}

/** Who holds a key, as a person says it. */
export const callerName = (key: string): string => CALLED[key] ?? key

export function CallerFace({ name }: { name: string }) {
  const who = useAddress()(name)
  if (name.startsWith('claude')) return <IconTile src="/icon-claude.svg" size={26} />
  if (name === 'health check') return <IconTile src="/icon-litellm.webp" size={26} />
  return <Face owner={who.owner} icon={KeyRound} size={26} />
}

function CallerRow({ c, today }: { c: Caller; today: string }) {
  const { short, all } = askedFor(c)
  const many = c.requests > 0 && c.failed / c.requests > 0.05
  return (
    <li className={cn(GRID, TABLE_ROW)}>
      <div className="flex min-w-0 items-center gap-3" title={c.note ?? c.name}>
        <CallerFace name={c.name} />
        <div className="min-w-0">
          <span className="flex min-w-0 items-center gap-2">
            <span className={CELL_NAME}>{callerName(c.name)}</span>
            {!c.live && <Chip tone="warn">Taken away</Chip>}
          </span>
          <p className={PHONE_SUB}>
            {[
              short === '' ? null : short,
              c.failed > 0 ? `${num(c.failed)} failed` : null,
              c.latencyMs === null ? null : ms(c.latencyMs),
            ]
              .filter((x) => x !== null)
              .join(', ')}
          </p>
        </div>
      </div>
      <span className={cn(CELL_QUIET, MID, 'truncate')} title={all}>
        {short}
      </span>
      <span className="text-right text-foreground text-ui tabular-nums">{num(c.requests)}</span>
      <span className={cn(NUM, MID)}>{c.tokens > 0 ? compact(c.tokens) : DASH}</span>
      <span className={cn(NUM, WIDE)}>{c.latencyMs === null ? DASH : ms(c.latencyMs)}</span>
      <span className={cn(NUM, MID, 'inline-flex items-center justify-end gap-2')}>
        {many && <Dot state="bad" />}
        <span className={many ? 'text-foreground' : undefined}>{num(c.failed)}</span>
      </span>
      <span className={cn(NUM, WIDE, 'whitespace-nowrap')}>{ago(c.last, today)}</span>
    </li>
  )
}

/** The ledger knows the day, not the hour; counted from its own last day, not from this clock. */
function ago(date: string | null, today: string): string {
  if (date === null || date === '') return DASH
  const days = Math.round((Date.parse(today) - Date.parse(date)) / 86_400_000)
  return Number.isFinite(days) ? daysAgo(days) : date
}
