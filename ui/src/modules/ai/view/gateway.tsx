import { useState } from 'react'
import { Find, useCut } from '../../../components/cut'
import { PageState } from '../../../components/parts'
import { useSources } from '../../../components/server/reads'
import { Dot, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { num } from '../../../lib/format'
import type { GatewayData } from '../data/gateway'
import { LitellmView } from './litellm'
import { OUTSIDE } from './providers/jobs'
import { nameOfPrefix } from './providers/sources'
import {
  CELL_MONO,
  CELL_NAME,
  CELL_QUIET,
  PHONE_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from './shared'

// Server › AI › Requests: LiteLLM's page, then every model that can be asked for and who has it.

const MODE: Record<string, string> = {
  audio_speech: 'Text to speech',
  audio_transcription: 'Speech to text',
  embedding: 'Search by meaning',
  image_generation: 'Pictures',
}
const modeWord = (m: string | null): string => {
  const w = MODE[m ?? ''] ?? (m ?? 'chat').replace(/_/g, ' ')
  return w.charAt(0).toUpperCase() + w.slice(1)
}

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.5fr)_8rem_minmax(0,1fr)_minmax(0,1.5fr)]',
  '@max-[60rem]/table:grid-cols-[minmax(0,1.5fr)_8rem_minmax(0,1fr)]',
  '@max-[38rem]/table:grid-cols-[minmax(0,1fr)]',
)
const WIDE = '@max-[60rem]/table:hidden'
const MID = '@max-[38rem]/table:hidden'

export function GatewayView({ data }: { data: GatewayData }) {
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={data.configured && data.routing.error === null ? 'ok' : 'off'} />
          {!data.configured
            ? 'Not set up'
            : data.routing.error !== null
              ? 'It could not be asked now'
              : `Answers, ${num(data.routing.routes.length)} models to ask`}
        </span>
      </PageState>
      <LitellmView data={data} />
      {data.configured && <Models data={data} />}
    </>
  )
}

function Models({ data }: { data: GatewayData }) {
  const { routing, machineNames } = data
  const [find, setFind] = useState('')
  const sources = useSources().value
  const whose = (d: { node: string; kind: string }) =>
    d.node === OUTSIDE
      ? (sources?.find((s) => s.id === d.kind)?.name ?? nameOfPrefix(d.kind))
      : (machineNames[d.node] ?? d.node)
  const rows = routing.routes
    .map((r) => ({
      ...r,
      who: r.daedalus === null ? (r.host ?? 'Outside the house') : whose(r.daedalus),
    }))
    .sort((a, b) => Number(a.daedalus === null) - Number(b.daedalus === null))
  const word = find.trim().toLowerCase()
  const found =
    word === ''
      ? rows
      : rows.filter((r) =>
          `${r.alias} ${r.upstream} ${r.who} ${modeWord(r.mode)}`.toLowerCase().includes(word),
        )
  const { shown, more } = useCut(found, 12)
  const out = rows.filter((r) => r.daedalus?.node === OUTSIDE).length
  const set = rows.filter((r) => r.daedalus === null).length
  const parts = [
    { n: rows.length - out - set, says: 'at home' },
    { n: out, says: 'from outside the house' },
    { n: set, says: "from the server's configuration" },
  ].filter((p) => p.n > 0)
  return (
    <Section
      id="models"
      title="Models"
      note={`${num(rows.length)} can be asked for: ${parts.map((p) => `${num(p.n)} ${p.says}`).join(', ')}`}
      aside={<Find value={find} onChange={setFind} label="Find a model" />}
      className="mt-11"
    >
      {routing.error !== null && (
        <p className="m-0 mb-3 text-danger-ink text-ui">{routing.error}</p>
      )}
      <ul className={TABLE} aria-label="Models">
        {found.length > 0 && (
          <li aria-hidden="true" className={cn(GRID, TABLE_HEAD, MID)}>
            <span>Asked for as</span>
            <span>For</span>
            <span>Answered by</span>
            <span className={WIDE}>Model</span>
          </li>
        )}
        {shown.map((r) => (
          <li key={`${r.alias} ${r.id ?? ''}`} className={cn(GRID, TABLE_ROW)}>
            <div className="min-w-0">
              <p className={cn(CELL_NAME, 'm-0')} title={r.alias}>
                {r.alias}
              </p>
              <p className={PHONE_SUB}>{`${modeWord(r.mode)}, ${r.who}`}</p>
            </div>
            <span className={cn(CELL_QUIET, MID)}>{modeWord(r.mode)}</span>
            <span className={cn(CELL_QUIET, MID, 'truncate')} title={r.host ?? undefined}>
              {r.who}
            </span>
            <span className={cn(CELL_MONO, WIDE)} title={r.upstream}>
              {r.upstream}
            </span>
          </li>
        ))}
        {found.length === 0 && (
          <li className={TABLE_EMPTY}>
            {word !== ''
              ? 'No model has that in its name'
              : routing.error === null
                ? 'No model can be asked for'
                : 'Not known until LiteLLM answers'}
          </li>
        )}
      </ul>
      {more}
      <p className="explain">
        A model of a computer at home comes and goes with that computer's own list, and one from
        outside with what its source is set to have. The others are in the configuration of the
        server.
      </p>
    </Section>
  )
}
