import { useRouter } from '@tanstack/react-router'
import { Boxes, Code, Package } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { called } from '../../lib/called'
import { cn } from '../../lib/cn'
import { ceremonyFor } from '../../lib/image-ceremony'
import { markOf } from '../../lib/marks'
import { allPages, type Page } from '../../lib/places'
import { errorText } from '../../lib/redact'
import { type QueueItem, withItem, withoutItem } from '../../lib/update-queue'
import { carried, type Pin, pinsOf } from '../../lib/updates'
import type { UpdatesData } from '../../modules/system/data/updates'
import {
  clearUpdateQueueFn,
  fetchImageUpdateStatus,
  queueUpdateFn,
  requestImageUpdateFn,
  unqueueUpdateFn,
} from '../../server/updates'
import { useEsc } from '../esc'
import { useWaiting } from '../home/reads'
import { IconTile } from '../icon-tile'
import { PageState } from '../parts'
import { MadeOf } from '../server/made-of'
import { usePolledStatus } from '../status'
import { useModules } from '../tab-status'
import { useTools } from '../tools/read'
import { Button } from '../ui/button'
import { DaedalusUpdate, EngineVersions, engineSays } from './daedalus'
import { UpdateGroup, UpdateRow } from './list'
import { QueueBar } from './queue'
import { PinReader, ReaderHead } from './reader'
import { ranSays, Steps, Wrote } from './run'
import { CheckNow, UpdatesLine } from './state'

// What can be updated: the list at the left, and at the right what is new in the one that is open.
//
// The ticked ones are the queue the controller keeps, so the phone and Claude see the same. They move
// as one change, and go back together when one of them does not come up.

const DAEDALUS = 'daedalus'
/** All the ticked ones, for a no to the bar. */
const ALL = '*'
const andAll = (names: readonly string[]) =>
  names.length < 2
    ? (names[0] ?? 'It')
    : `${names.slice(0, -1).join(', ')} and ${names.at(-1) ?? ''}`

export function ReadyView({ d }: { d: UpdatesData }) {
  const router = useRouter()
  const modules = useModules()
  const pins = useMemo(() => pinsOf(d), [d])
  const [queue, setQueue] = useState<QueueItem[]>(d.queue)
  useEffect(() => setQueue(d.queue), [d.queue])
  const [picked, setPicked] = useState<string | null>(null)
  useEsc(picked !== null, () => setPicked(null))
  const [tags, setTags] = useState<Record<string, string>>({})
  // What this browser asked for, so its end is told here and an old one is not.
  const [asked, setAsked] = useState<QueueItem[] | null>(null)
  // Pressed in the bar of the ticked ones, so a no is said there.
  const [together, setTogether] = useState(false)

  const poll = usePolledStatus({
    initial: d.status,
    fetch: () => fetchImageUpdateStatus(),
    onSettle: (s) => {
      const done = asked !== null && asked.length > 0 && s.state === 'done'
      void (
        done ? clearUpdateQueueFn({ data: { completed: asked } }).then(setQueue) : Promise.resolve()
      )
        .catch(() => undefined)
        .then(() => router.invalidate())
    },
  })

  const withOther = carried(pins)
  const ready = pins.filter((p) => p.behind && !p.held && !withOther.has(p.row.container))
  const held = pins.filter((p) => p.behind && p.held)
  const engine = d.engine.verdict !== 'current' && d.engine.verdict !== 'unknown'
  const elsewhere = useElsewhere(new Set([...ready.map((p) => p.name), 'Daedalus']), modules)

  const first = ready[0]?.key ?? (engine ? DAEDALUS : (held[0]?.key ?? null))
  const at = picked ?? first
  const p = pins.find((x) => x.key === at)
  const nameOf = (container: string) =>
    pins.find((x) => x.row.container === container)?.name ?? container

  const item = (x: Pin, tag = tags[x.key] ?? null): QueueItem => {
    const now = x.row.tag ?? ''
    const to = tag ?? x.row.target
    const toTag = to === null || to === now ? null : to
    return {
      container: x.row.container,
      toTag,
      tag: now,
      lockstep: x.row.lockstep,
      ceremony: ceremonyFor({ ...x.row, tag: now }, toTag),
      typed: '',
    }
  }
  const isTicked = (x: Pin) => queue.some((q) => q.container === x.row.container)
  // It is shown at once; when the server says no, it is as it was, and the reason is told there.
  const [refused, setRefused] = useState<{ of: string; says: string } | null>(null)
  const ask = (
    of: string,
    change: (q: QueueItem[]) => QueueItem[],
    back: (q: QueueItem[]) => QueueItem[],
    answer: Promise<unknown>,
  ) => {
    setQueue(change)
    setRefused(null)
    answer.catch((e: unknown) => {
      setQueue(back)
      setRefused({ of, says: errorText(e) })
    })
  }
  /** One as it stood, whatever was ticked since. */
  const asWas = (container: string) => {
    const was = queue.find((q) => q.container === container)
    return (q: QueueItem[]) => (was === undefined ? withoutItem(q, container) : withItem(q, was))
  }
  const put = (it: QueueItem) =>
    ask(it.container, (q) => withItem(q, it), asWas(it.container), queueUpdateFn({ data: it }))
  const tick = (x: Pin) => {
    const { container } = x.row
    if (!isTicked(x)) return put(item(x))
    ask(
      container,
      (q) => withoutItem(q, container),
      asWas(container),
      unqueueUpdateFn({ data: { container } }),
    )
  }
  const choose = (x: Pin, tag: string) => {
    setTags((t) => ({ ...t, [x.key]: tag }))
    if (isTicked(x)) put(item(x, tag))
  }

  const run = (reviewed: QueueItem[], bar: boolean) => {
    setTogether(bar)
    setRefused(null)
    setAsked(reviewed)
    window.scrollTo({ top: 0 })
    poll.start(async () => {
      const r = await requestImageUpdateFn({ data: { targets: [], confirm: [], reviewed } })
      return r.ok ? { ok: true, value: r.id } : { ok: false, reason: r.reason }
    })
  }

  const row = (x: Pin) => (
    <UpdateRow
      key={x.key}
      name={x.name}
      says={x.to === 'a new build' ? `${x.from}, a new build` : `${x.from} to ${x.to}`}
      icon={x.icon}
      Fallback={x.row.kind === 'manual' ? Package : Boxes}
      on={at === x.key}
      careful={!x.held && x.careful}
      ticked={isTicked(x)}
      {...(x.held ? {} : { onTick: () => tick(x) })}
      tickable={!poll.running}
      refused={refused?.of === x.row.container ? refused.says : null}
      onOpen={() => {
        setPicked(picked === x.key ? null : x.key)
        setAsked(null)
      }}
    />
  )

  const running = poll.running || (asked !== null && poll.refusal === null)
  const none = ready.length === 0 && !engine && elsewhere.length === 0
  const open = picked !== null || running
  return (
    <>
      <PageState>
        <UpdatesLine d={d} />
        <CheckNow at={d.checkedAt} />
      </PageState>
      <MadeOf of="updates" />
      <div className="grid grid-cols-[288px_minmax(0,1fr)] gap-x-14 @max-[52rem]/page:grid-cols-1">
        <div className={cn('flex flex-col gap-6 self-start', open && '@max-[52rem]/page:hidden')}>
          {none && (
            <p className="m-0 text-body text-muted-foreground">
              Everything runs its newest version.
            </p>
          )}
          {!none && (
            <UpdateGroup>
              {ready.map(row)}
              {engine && (
                <UpdateRow
                  name="Daedalus"
                  says={engineSays[d.engine.verdict]}
                  icon="/icon.svg"
                  full
                  Fallback={Code}
                  on={at === DAEDALUS}
                  onOpen={() => {
                    setPicked(picked === DAEDALUS ? null : DAEDALUS)
                    setAsked(null)
                  }}
                />
              )}
              {elsewhere.map(({ name, page, icon }) => (
                <UpdateRow
                  key={name}
                  name={name}
                  says="On its own page"
                  icon={icon}
                  Fallback={Boxes}
                  {...(page === undefined ? {} : { to: page.to })}
                />
              ))}
            </UpdateGroup>
          )}
          {held.length > 0 && <UpdateGroup title="Held on purpose">{held.map(row)}</UpdateGroup>}
        </div>
        <div className={cn('min-w-0', !open && '@max-[52rem]/page:hidden')}>
          {running ? (
            <Running
              poll={poll}
              names={(asked ?? []).map((q) => nameOf(q.container))}
              fallback={poll.status.targets.map(nameOf)}
              onDone={() => {
                setAsked(null)
                setPicked(null)
              }}
            />
          ) : at === DAEDALUS ? (
            <article className="flex flex-col gap-5">
              <ReaderHead
                onBack={() => setPicked(null)}
                icon={<IconTile src="/icon.svg" size={52} full />}
                name="Daedalus"
                versions={<EngineVersions e={d.engine} />}
              />
              <DaedalusUpdate e={d.engine} />
            </article>
          ) : (
            p !== undefined && (
              <PinReader
                key={p.key}
                p={p}
                chosen={tags[p.key] ?? null}
                onChoose={(t) => choose(p, t)}
                busy={poll.running}
                refusal={
                  asked?.some((q) => q.container === p.row.container) === true && !together
                    ? poll.refusal
                    : null
                }
                quiet={queue.length > 0}
                onUpdate={(toTag, typed) => run([{ ...item(p, toTag), typed }], false)}
                onBack={() => setPicked(null)}
              />
            )
          )}
        </div>
      </div>
      {!running && (
        <QueueBar
          queue={queue}
          nameOf={nameOf}
          busy={poll.running}
          onClear={() =>
            ask(
              ALL,
              () => [],
              () => queue,
              clearUpdateQueueFn({ data: { completed: queue } }),
            )
          }
          refusal={refused?.of === ALL ? refused.says : together ? poll.refusal : null}
          onRun={(q) => run(q, true)}
        />
      )}
    </>
  )
}

/** What waits for an update of its own kind: a tool, the version of a game. */
function useElsewhere(mine: ReadonlySet<string>, modules: ReturnType<typeof useModules>) {
  const names = useWaiting().value?.things.find((t) => t.kind === 'updates')?.names ?? []
  const pages = allPages(modules)
  const tools = useTools().value?.tools ?? []
  return names
    .filter((n) => !mine.has(called(n)))
    .map((name): { name: string; page: Page | undefined; icon: string | null } => {
      const tool = tools.find((t) => t.name === name)
      const id = tool?.id ?? name.toLowerCase().replace(/\s+/g, '-')
      return {
        name,
        icon: markOf(id),
        page: pages.find((x) =>
          tool === undefined
            ? x.label === name || x.key.endsWith(`/${id}`)
            : x.key === '/computers/tools',
        ),
      }
    })
    .filter((x) => x.page !== undefined)
}

function Running({
  poll,
  names,
  fallback,
  onDone,
}: {
  poll: ReturnType<typeof usePolledStatus<UpdatesData['status']>>
  names: string[]
  fallback: string[]
  onDone: () => void
}) {
  // Until the run writes its first word, the answer is still the one before.
  const s =
    poll.running && poll.status.state !== 'running'
      ? { ...poll.status, state: 'running' as const, phase: 'validating', error: '', moves: [] }
      : poll.status
  const all = names.length > 0 ? names : fallback
  const { title, says } = ranSays(s, andAll(all), all.length > 1)
  return (
    <section aria-live="polite" className="flex flex-col gap-5">
      <header>
        <h2 className="m-0 text-section [overflow-wrap:anywhere]">{title}</h2>
        <p className="m-0 text-body text-muted-foreground">{says}</p>
      </header>
      {(poll.running || s.state === 'failed') && <Steps status={s} />}
      {s.moves.length > 0 && (
        <ul className="m-0 list-none p-0 text-ui">
          {s.moves.map((m) => (
            <li
              key={m.container}
              className="flex min-h-11 items-center gap-4 border-border border-t py-2"
            >
              <b className="min-w-0 flex-1 truncate font-semibold">{m.container}</b>
              <span className="text-muted-foreground tabular-nums">
                {m.changed
                  ? m.fromTag === m.toTag
                    ? `${m.toTag}, a new build`
                    : `${m.fromTag} to ${m.toTag}`
                  : `${m.toTag}, as it was`}
              </span>
            </li>
          ))}
        </ul>
      )}
      {!poll.running && <Wrote status={s} />}
      {!poll.running && (
        <Button type="button" className="self-start" onClick={onDone}>
          Done
        </Button>
      )}
    </section>
  )
}
