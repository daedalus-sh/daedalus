import { Link } from '@tanstack/react-router'
import { useEffect, useRef, useState } from 'react'
import { photoOf } from '../../../../components/device/photo'
import { useParts } from '../../../../components/hardware/use-parts'
import { OS_MARK } from '../../../../components/machine-head'
import { Dot } from '../../../../components/viz'
import { cn } from '../../../../lib/cn'
import { num } from '../../../../lib/format'
import type { NodeRow } from '../../../../lib/repo/nodes'
import type { Answerer, Job } from './jobs'
import { SourceMark } from './source-mark'
import { kindOfPrefix, stateOf } from './sources'

// Who does what: each job with a line to the computer that answers it. The more it is asked, the
// thicker the line; a dashed one leads to a computer that is asleep.

const ROW = 46
const STEP = 'transition-opacity duration-[120ms] motion-reduce:transition-none'
const FAR = 'opacity-25'
/** The page has made room for a panel by then. */
const SETTLED_MS = 220
/** The least room a computer takes. */
const SPOT = 118

export type Seen = { says: string; node: Pick<NodeRow, 'os' | 'name' | 'policy' | 'device'> }

/** Where each computer stands: at the middle of its jobs, and none over another. */
function places(of: Answerer[]) {
  const total = of.reduce((n, a) => n + a.jobs.length, 0)
  const height = Math.max(total * ROW, of.length * SPOT)
  // With fewer jobs than room, the jobs stand in the middle of it.
  let y = (height - total * ROW) / 2
  const at = of.map((a) => {
    const first = y
    y += a.jobs.length * ROW
    return { a, first, mid: (first + y) / 2 }
  })
  let low = height - SPOT / 2
  for (const p of [...at].reverse()) {
    p.mid = Math.min(p.mid, low)
    low = p.mid - SPOT
  }
  let top = SPOT / 2
  for (const p of at) {
    p.mid = Math.max(p.mid, top)
    top = p.mid + SPOT
  }
  return { at, height }
}

export function Picture({
  of,
  seen,
  open,
  onOpen,
}: {
  of: Answerer[]
  seen: ReadonlyMap<string, Seen>
  /** The source whose panel is open. */
  open: string | null
  onOpen: (source: string) => void
}) {
  const { at, height } = places(of)
  // What the pointer is on: a job, or a computer with all of its jobs. The rest steps back.
  const [lit, setLit] = useState<{ a: string; j?: string } | null>(null)
  const off = (a: string, j?: string) =>
    lit !== null && (lit.a !== a || (lit.j !== undefined && j !== undefined && lit.j !== j))
  const on = (a: string, j?: string) => ({
    onPointerEnter: () => setLit(j === undefined ? { a } : { a, j }),
    onPointerLeave: () => setLit(null),
  })
  const most = Math.max(1, ...of.flatMap((a) => a.jobs.map((j) => j.asked ?? 0)))
  return (
    <>
      <div
        className="grid grid-cols-[290px_minmax(60px,1fr)_minmax(0,300px)] gap-x-4 @max-[56rem]/page:grid-cols-[272px_minmax(40px,1fr)_280px] @max-[42rem]/page:hidden"
        style={{ height }}
      >
        <ul className="relative m-0 list-none p-0" aria-label="What AI does">
          {at.flatMap(({ a, first }) =>
            a.jobs.map((j, i) => (
              <li
                key={`${a.key} ${j.key}`}
                className={cn(
                  'absolute inset-x-0 flex h-[46px] items-center',
                  STEP,
                  off(a.key, j.key) && FAR,
                )}
                style={{ top: first + i * ROW }}
                {...on(a.key, j.key)}
              >
                <JobLine job={j} awake={a.awake} />
              </li>
            )),
          )}
        </ul>
        <svg
          viewBox={`0 0 100 ${String(height)}`}
          preserveAspectRatio="none"
          className="h-full w-full select-none fill-none"
          aria-hidden="true"
        >
          {at.flatMap(({ a, first, mid }) =>
            a.jobs.map((j, i) => {
              const y = first + (i + 0.5) * ROW
              const d = `M0 ${String(y)} C55 ${String(y)} 45 ${String(mid)} 100 ${String(mid)}`
              const near = lit !== null && !off(a.key, j.key)
              return (
                <g key={`${a.key} ${j.key}`} {...on(a.key, j.key)}>
                  <path
                    d={d}
                    vectorEffect="non-scaling-stroke"
                    strokeLinecap="round"
                    className={cn(
                      STEP,
                      a.awake ? 'stroke-(--chart-1)' : near ? 'stroke-foreground' : 'stroke-faint',
                      off(a.key, j.key) && FAR,
                    )}
                    strokeWidth={a.awake ? 1.5 + ((j.asked ?? 0) / most) * 5 : near ? 1.5 : 1}
                    strokeDasharray={a.awake ? undefined : '3 4'}
                  />
                  {/* Wide enough for a pointer to stay on. */}
                  <path
                    d={d}
                    vectorEffect="non-scaling-stroke"
                    strokeWidth={14}
                    className="stroke-transparent [pointer-events:stroke]"
                  />
                </g>
              )
            }),
          )}
        </svg>
        <div className="relative">
          {at.map(({ a, mid }) => (
            <div
              key={a.key}
              className={cn(
                'absolute inset-x-0 flex -translate-y-1/2 items-center',
                STEP,
                off(a.key) && FAR,
              )}
              style={{ top: mid }}
              {...on(a.key)}
            >
              <Spot a={a} seen={seen.get(a.machine?.machine ?? '')} open={open} onOpen={onOpen} />
            </div>
          ))}
        </div>
      </div>

      {/* On a phone each computer comes first, then what it does. */}
      <div className="hidden flex-col gap-8 @max-[42rem]/page:flex">
        {of.map((a) => (
          <section key={a.key} aria-label={a.name}>
            <Spot a={a} seen={seen.get(a.machine?.machine ?? '')} open={open} onOpen={onOpen} />
            <ul className="m-0 mt-3 list-none p-0">
              {a.jobs.map((j) => (
                <li
                  key={j.key}
                  className="flex min-h-[54px] items-center border-border border-t last:border-b"
                >
                  <JobLine job={j} awake={a.awake} />
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </>
  )
}

function JobLine({ job: j, awake }: { job: Job; awake: boolean }) {
  return (
    <div className="flex w-full min-w-0 items-center gap-3" title={j.title}>
      <span
        className={cn(
          'grid size-8 flex-none place-items-center rounded-[23%] bg-raised',
          awake ? 'text-foreground' : 'text-muted-foreground',
        )}
      >
        <j.icon size={17} strokeWidth={1.75} aria-hidden="true" />
      </span>
      <span className="min-w-0 flex-1 leading-[1.35]">
        <b className="block truncate text-ui font-semibold text-foreground">{j.name}</b>
        <span className="block truncate text-note text-muted-foreground">{j.model}</span>
      </span>
      <span className="flex-none text-note text-muted-foreground tabular-nums">
        {/* Its computer says why there is none. */}
        {awake && j.asked !== null && num(j.asked)}
      </span>
    </div>
  )
}

/* All of it is pressed: a computer leads to its models below, a source opens beside the page. */
const PRESSED =
  'relative isolate block w-full min-w-0 cursor-pointer border-0 bg-transparent p-0 text-left text-inherit no-underline outline-none hover:no-underline before:absolute before:-inset-x-3 before:-inset-y-2.5 before:-z-10 before:rounded-xl before:transition-colors before:duration-[120ms] hover:before:bg-raised active:before:bg-press focus-visible:before:ring-2 focus-visible:before:ring-ring'

function Spot({
  a,
  seen,
  open,
  onOpen,
}: {
  a: Answerer
  seen: Seen | undefined
  open: string | null
  onOpen: (source: string) => void
}) {
  const { machine, source } = a
  const spot = useRef<HTMLButtonElement>(null)
  const opened = source !== null && open === source.id
  // The panel makes the page narrower, and the picture then stands in another order: what was
  // pressed stays in sight.
  useEffect(() => {
    if (!opened) return
    const t = setTimeout(() => spot.current?.scrollIntoView({ block: 'nearest' }), SETTLED_MS)
    return () => clearTimeout(t)
  }, [opened])
  if (machine !== null)
    return (
      <Link
        to="/c/$category"
        params={{ category: 'ai' }}
        search={{ tab: 'providers', machine: machine.id }}
        hash="models"
        className={PRESSED}
      >
        <Computer a={a} seen={seen} />
      </Link>
    )
  if (source === null) return <Computer a={a} seen={seen} />
  return (
    <button
      ref={spot}
      type="button"
      aria-expanded={opened}
      className={cn(
        PRESSED,
        'scroll-my-8',
        opened && 'before:bg-selected hover:before:bg-selected',
      )}
      onClick={() => onOpen(source.id)}
    >
      <Computer a={a} seen={seen} />
    </button>
  )
}

/** Only phrasing inside: it stands in a link or a button. */
function Computer({ a, seen }: { a: Answerer; seen: Seen | undefined }) {
  const m = a.machine
  const parts = useParts()
  const n = seen?.node
  const photo =
    m?.machine === 'box'
      ? (parts.server('case')?.photo ?? null)
      : n === undefined
        ? null
        : photoOf(parts, n.os, n.device?.model, n.policy.hardware, n.name)
  const state = a.source === null ? null : stateOf(a.source)
  const os = m === null ? undefined : OS_MARK[m.os]
  const loaded = m?.models.filter((x) => x.loaded !== null) ?? []
  const gb = loaded.reduce((n, x) => n + (x.sizeGb ?? 0), 0)
  return (
    <span className="flex min-w-0 items-center gap-5">
      <span className="grid w-[96px] flex-none place-items-center max-rail:w-16">
        {photo !== null ? (
          <img
            src={photo.src}
            width={photo.width}
            height={photo.height}
            alt=""
            className={cn(
              'h-auto max-h-24 w-auto max-w-full',
              !a.awake && 'opacity-45 grayscale dark:opacity-80 dark:brightness-200',
            )}
          />
        ) : os !== undefined ? (
          <img
            src={os.src}
            alt=""
            className={cn(
              'size-14 max-rail:size-11',
              os.invert && 'dark:invert',
              !a.awake && 'opacity-45',
            )}
          />
        ) : (
          <SourceMark
            kind={a.source?.kind ?? kindOfPrefix(a.key.replace(/^out:/, ''))}
            className={cn('size-12 max-rail:size-10', !a.awake && 'opacity-45')}
          />
        )}
      </span>
      <span className="min-w-0">
        <span className="block truncate text-[1.0625rem] font-semibold text-foreground">
          {a.name}
        </span>
        <span className="mt-0.5 flex items-center gap-2 text-muted-foreground text-ui">
          {m !== null ? (
            <>
              <Dot state={a.awake ? 'ok' : 'off'} />
              <span className="min-w-0">
                {a.awake ? 'Awake' : (seen?.says ?? 'Asleep').replace(/\.$/, '')}
              </span>
            </>
          ) : state === null || state.dot === 'ok' ? (
            'Outside the house'
          ) : (
            <>
              <Dot state={state.dot} />
              {state.says}
            </>
          )}
        </span>
        {loaded.length > 0 && (
          <span className="mt-0.5 block text-muted-foreground text-note tabular-nums">
            {loaded.length === 1 ? '1 model ready' : `${num(loaded.length)} models ready`}
            {gb > 0 && `, ${num(gb, 1)} GB`}
          </span>
        )}
      </span>
    </span>
  )
}
