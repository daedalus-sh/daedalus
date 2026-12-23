import type { ReactNode } from 'react'
import { LogPart } from '../../../components/parts'
import { Changelog } from '../../../components/release-notes'
import { BarList, Columns, Dot, Facts, Section } from '../../../components/viz'
import { compact, DASH, ms, num, pct } from '../../../lib/format'
import { dayOf } from '../../../lib/home'
import type { LitellmData } from '../data/litellm'
import { FOOT } from './shared'

const day = (date: string | undefined, now: string | undefined): string =>
  date === undefined
    ? ''
    : date === now
      ? 'Today'
      : dayOf(Date.parse(`${date}T12:00:00`) / 1000, Date.parse(`${now ?? date}T12:00:00`))

function Bars({
  data,
  title,
  of,
  total,
  failed,
  height,
  children,
}: {
  data: LitellmData
  title: string
  of: (d: LitellmData['daily'][number]) => number
  total: number
  failed: boolean
  height: number
  children?: ReactNode
}) {
  const last = data.daily.at(-1)?.date
  const peak = Math.max(0, ...data.daily.map(of))
  return (
    <Section
      title={title}
      note={`${compact(total)} in ${data.window.days === 14 ? 'two weeks' : `${String(data.window.days)} days`}`}
      aside={peak === 0 ? undefined : `Peak ${compact(peak)}`}
    >
      <div className="[&_.group]:max-w-none [&>div]:gap-[3px]">
        <Columns
          points={data.daily.map((d) => ({
            label: day(d.date, last),
            value: of(d),
            display: `${num(of(d))}${failed && d.failed > 0 ? `, ${num(d.failed)} failed` : ''}`,
            ...(failed ? { failed: d.failed } : {}),
          }))}
          height={height}
          empty="Nothing was asked"
        />
      </div>
      <p className="m-0 mt-1.5 flex justify-between text-muted-foreground text-note tabular-nums">
        <span>{day(data.daily[0]?.date, last)}</span>
        <span>{day(last, last)}</span>
      </p>
      {children}
    </Section>
  )
}

/** How much was asked each day, and how much of it failed. */
export function RequestDays({
  data,
  height = 120,
  children,
}: {
  data: LitellmData
  height?: number
  children?: ReactNode
}) {
  return (
    <Bars
      data={data}
      title="Requests a day"
      of={(d) => d.requests}
      total={data.window.requests}
      failed
      height={height}
    >
      {children}
    </Bars>
  )
}

export function TokenDays({ data, height = 120 }: { data: LitellmData; height?: number }) {
  return (
    <Bars
      data={data}
      title="Tokens a day"
      of={(d) => d.tokens}
      total={data.window.tokens}
      failed={false}
      height={height}
    />
  )
}

const ASKED: Record<string, string> = {
  'chat/completions': 'An answer',
  completions: 'An answer, the old way',
  embeddings: 'A search by meaning',
  rerank: 'Results in order',
  'audio/transcriptions': 'Speech as text',
  'audio/speech': 'Text as speech',
  'images/generations': 'A picture',
}

/** Now, and what the requests of the window were for. */
export function RightNow({ data }: { data: LitellmData }) {
  const { window: total } = data
  const busy = (data.inFlight ?? 0) > 0
  return (
    <>
      <Section title="Right now">
        <Facts
          list
          rows={[
            {
              k: 'Being answered',
              v: (
                <span className="inline-flex items-center gap-2">
                  {busy && <Dot state="run" />}
                  {data.inFlight === null ? DASH : num(data.inFlight)}
                </span>
              ),
            },
            { k: 'Today', v: volume(data.today) },
            { k: `${String(total.days)} days`, v: volume(total) },
            {
              k: 'Failed',
              v:
                total.requests === 0
                  ? DASH
                  : `${num(total.failed)}, ${pct((total.failed / total.requests) * 100)}`,
            },
            { k: 'LiteLLM adds', v: ms(data.overheadMs) },
          ]}
        />
        {data.partial && (
          <p className="m-0 mt-2 text-muted-foreground text-note">
            There is more than one page of these days, so the figures are the least it can be.
          </p>
        )}
      </Section>
      <Section title="What was asked for">
        <BarList
          items={data.endpoints.map((e) => ({
            label: ASKED[e.label] ?? e.label,
            value: e.value,
            display: num(e.value),
          }))}
        />
      </Section>
    </>
  )
}

type NeighbourData = LitellmData['neighbours'][number]

/** A container LiteLLM asks and that has no page of its own: its notes and its log, in Parts. */
export function NeighbourPair({ n }: { n: NeighbourData }) {
  return (
    <>
      <Changelog
        gap={n.gap}
        build={n.build}
        span={12}
        title={n.label}
        foot={<p className={FOOT}>{n.note}</p>}
      />
      <LogPart
        source={{ container: n.container }}
        name={n.label}
        what={`${n.role.charAt(0).toUpperCase()}${n.role.slice(1)}`}
      />
    </>
  )
}

/** `1,217 requests, 171k tokens`, or a dash for a day with none. */
function volume(v: { requests: number; tokens: number } | null): string {
  if (v === null || v.requests === 0) return DASH
  return `${num(v.requests)} requests, ${compact(v.tokens)} tokens`
}
