import { Link } from '@tanstack/react-router'
import { Plus } from 'lucide-react'
import type { ReactNode } from 'react'
import type { StatusDocument } from '../../host/controller/generated'
import { accessoryOf, watchSays } from '../../lib/agent/accessory'
import { called, newer, updateAllOf, waitsForPress } from '../../lib/agent/updates'
import type { Machine, MachinesData } from '../../lib/dashboard/machines'
import { num } from '../../lib/format'
import { HERE } from '../../lib/places'
import { errorText } from '../../lib/redact'
import type { NodeRow } from '../../lib/repo/nodes'
import { saveNodePolicyFn } from '../../server/nodes'
import { Ago } from '../ago'
import { GuardedAwait } from '../error'
import { PlaceHead } from '../place-head'
import { deviceTo, rootOf } from '../shell/open'
import { useModules } from '../tab-status'
import { useOwn } from '../this-computer/own'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Dot, type DotState } from '../viz'
import { BelongsFirst, NotHeard } from './belongs'
import { Details, OpenRow, Wrong } from './kit'
import { spaced } from './manage/digits'
import { DevicePhoto, ServerPhoto } from './photo'

/** Away is how a phone spends its day and asleep how a computer does: neither is a fault. */
function state(n: NodeRow, own: string | null): { dot: DotState; words: ReactNode } {
  if (n.id === own) return { dot: 'ok', words: 'This one' }
  if (n.connected === null) return { dot: 'off', words: 'Not known now' }
  if (n.connected) return { dot: 'ok', words: n.light ? 'Open now' : 'On' }
  return {
    dot: 'off',
    words: (
      <>
        Seen <Ago at={n.lastSeenAt} />
      </>
    ),
  }
}

export function Devices({
  nodes,
  machines,
}: {
  nodes: NodeRow[]
  machines: Promise<MachinesData>
}) {
  const own = useOwn()
  const modules = useModules()
  const mine = nodes.filter((n) => n.state === 'approved')
  const home = rootOf(HERE, modules)
  // As many as there are pictures: a watch stands with its phone.
  const count = 1 + mine.length
  const quiet = mine.filter((n) => n.lastSeenAgo > LONG_SECS && n.connected === false)
  const tiles = (all: readonly Machine[] | null) => (
    <ul
      className="m-0 grid list-none grid-cols-2 gap-3 p-0 @min-[40rem]/page:grid-cols-3 @min-[60rem]/page:grid-cols-4"
      aria-label="Computers and phones"
    >
      <Tile to={home.to} name={HERE.label} dot="ok" words="On">
        <ServerPhoto className="h-full w-full" />
      </Tile>
      {mine.map((n) => {
        const watch = accessoryOf(n)
        const s = state(n, own?.id ?? null)
        const m = all?.find((x) => x.node?.id === n.id)
        return (
          <Tile
            key={n.id}
            to={deviceTo(n.id)}
            name={n.name}
            dot={s.dot}
            words={s.words}
            {...(watch === null
              ? {}
              : {
                  also: (
                    <Link
                      {...deviceTo(watch.id)}
                      className="relative z-10 ml-4 flex min-w-0 text-ui text-muted-foreground hover:text-foreground max-rail:after:absolute max-rail:after:-inset-x-2 max-rail:after:-top-1 max-rail:after:h-11"
                    >
                      <span className="truncate">
                        {watch.name}
                        {watchSays(watch.facts) !== null && `, ${watchSays(watch.facts)}`}
                      </span>
                    </Link>
                  ),
                })}
          >
            {/* What it is comes with its last report: until then its place is kept. */}
            {all === null && !n.light ? null : (
              <>
                <DevicePhoto
                  os={n.os}
                  name={n.name}
                  model={m?.shape?.model ?? n.device?.model ?? null}
                  hardware={n.policy.hardware}
                  asleep={n.connected === false && !n.light}
                  className={watch === null ? 'h-full min-w-0 flex-1' : 'h-full w-auto'}
                />
                {watch !== null && (
                  <DevicePhoto
                    os="watchos"
                    model={watch.facts.model}
                    className="h-1/2 w-auto self-end"
                  />
                )}
              </>
            )}
          </Tile>
        )
      })}
    </ul>
  )
  return (
    <>
      <PlaceHead
        page="/computers"
        aside={
          <Button asChild variant="outline" className="max-rail:hidden">
            <Link to="/computers/manage">
              <Plus />
              Add
            </Link>
          </Button>
        }
      />
      <GuardedAwait
        resetKey="/computers"
        promise={machines.catch(() => null)}
        fallback={
          <>
            <Yours count={count} />
            {tiles(null)}
          </>
        }
      >
        {(d) => (
          <>
            <BelongsFirst who={d?.who ?? null} />
            {(d?.machines ?? []).map(
              (m) => m.pending !== null && <Wants key={m.pending.id} m={m} />,
            )}
            <Yours count={count} />
            {tiles(d?.machines ?? [])}
            <div className="mt-11">
              <NotHeard who={d?.who ?? null} />
              <Versions nodes={mine} machines={d?.machines ?? []} own={own?.id ?? null} />
              <Details
                title="What each does"
                place="computers#What each does"
                note="And who answers for the models"
              >
                <ul className="m-0 list-none p-0">
                  <OpenRow
                    to={{ to: '/computers/roles' }}
                    name="Claude, jobs, games and models"
                    sub="On or off, computer by computer"
                  />
                </ul>
              </Details>
              {quiet.length > 0 && (
                <Details
                  title="Not heard for long"
                  place="computers#Not heard for long"
                  note="A week or more"
                >
                  <ul className="m-0 list-none p-0">
                    {quiet.map((n) => (
                      <OpenRow
                        key={n.id}
                        to={deviceTo(n.id, 'settings')}
                        name={n.name}
                        sub="If it is gone for good, end its access"
                        side={<Ago at={n.lastSeenAt} />}
                      />
                    ))}
                  </ul>
                </Details>
              )}
            </div>
          </>
        )}
      </GuardedAwait>
    </>
  )
}

const LONG_SECS = 7 * 86_400

const Yours = ({ count }: { count: number }) => (
  <h2 className="m-0 mb-3 flex items-baseline gap-2 text-section">
    Yours <span className="font-normal text-muted-foreground tabular-nums">{num(count)}</span>
  </h2>
)

function Tile({
  to,
  name,
  dot,
  words,
  also,
  children,
}: {
  to: ReturnType<typeof deviceTo>
  name: string
  dot: DotState
  words: ReactNode
  /** Its watch, a page of its own. */
  also?: ReactNode
  children: ReactNode
}) {
  return (
    <li
      className="relative flex min-w-0 flex-col rounded-xl bg-raised p-4 hover:bg-lifted max-rail:p-3"
      data-place={`computers#${name}`}
    >
      <span className="mb-4 flex h-32 items-center justify-center gap-2.5 max-rail:mb-3 max-rail:h-24">
        {children}
      </span>
      <Link
        {...to}
        data-row=""
        className="line-clamp-2 text-balance text-body font-semibold text-foreground no-underline after:absolute after:inset-0 after:rounded-xl hover:no-underline"
      >
        {name}
      </Link>
      <span className="flex min-w-0 items-center gap-2 text-ui text-muted-foreground">
        <Dot state={dot} />
        <span className="truncate">{words}</span>
      </span>
      {also}
    </li>
  )
}

/** A computer at the door: seen here first, let in on its own page. */
function Wants({ m }: { m: Machine }) {
  const p = m.pending
  if (p === null) return null
  return (
    <section
      className="mb-11 flex flex-wrap items-center gap-5 rounded-2xl bg-raised p-5"
      data-place="computers#Wants to join"
    >
      <DevicePhoto os={p.os ?? ''} className="size-16" />
      <div className="min-w-48 flex-1">
        <h2 className="m-0 text-detail">{p.hostname ?? 'A computer'} wants to join</h2>
        <p className="m-0 text-body text-muted-foreground">
          {p.pairing_code === null ? (
            'Compare its key with the one it shows.'
          ) : (
            <>
              Its screen should show{' '}
              <b className="font-semibold text-foreground tabular-nums">{spaced(p.pairing_code)}</b>
            </>
          )}
        </p>
      </div>
      <Button asChild>
        <Link to="/computers/manage">Look and approve</Link>
      </Button>
    </section>
  )
}

/** What is to be known of its version: a word beside it, or a line of its own when it waits. */
function updateWord(
  s: StatusDocument,
  newest: string | null,
  name: (build: string) => string,
): { text: string; long: boolean } | null {
  if (s.restart_pending) return { text: 'Restarting on the new version', long: true }
  if (newer(s.update_ready, s.version))
    return {
      text: waitsForPress(s)
        ? `${name(s.update_ready ?? '')} waits: it does not update by itself`
        : `${name(s.update_ready ?? '')} is installed soon`,
      long: true,
    }
  if (waitsForPress(s)) return { text: 'Does not update by itself', long: true }
  return s.version === newest ? { text: 'Newest', long: false } : null
}

/** Which Daedalus each has, and one press for those that wait. */
function Versions({
  nodes,
  machines,
  own,
}: {
  nodes: NodeRow[]
  machines: readonly Machine[]
  own: string | null
}) {
  const { run, busy, error, notice } = useAction()
  if (nodes.length === 0) return null
  const all = updateAllOf(machines)
  const newest = machines.reduce<string | null>((best, m) => {
    const v = m.status?.update_ready ?? m.status?.version ?? null
    return best === null || newer(v, best) ? v : best
  }, null)
  const name = (build: string) => called(build, ...machines.map((m) => m.status))
  return (
    <Details
      title="Daedalus on them"
      place="computers#Daedalus on them"
      note="Each updates by itself"
    >
      <ul className="m-0 list-none p-0">
        {nodes.map((n) => {
          const s = machines.find((m) => m.node?.id === n.id)?.status ?? null
          const v = s?.version ?? n.agentVersion
          const word = s === null || n.light ? null : updateWord(s, newest, name)
          return (
            <OpenRow
              key={n.id}
              to={deviceTo(n.id, n.light ? 'overview' : 'settings')}
              name={
                <>
                  {n.name}
                  {n.id === own && (
                    <span className="font-normal text-muted-foreground"> (this one)</span>
                  )}
                </>
              }
              {...(word === null || !word.long ? {} : { sub: word.text })}
              side={
                <span className="tabular-nums">
                  {word !== null && !word.long && `${word.text}, `}
                  {name(v)}
                </span>
              }
            />
          )
        })}
      </ul>
      {all !== null && (
        <div className="flex flex-wrap items-center gap-3">
          <Button
            variant="outline"
            disabled={busy}
            onClick={() =>
              run(
                async () => {
                  for (const t of all.targets)
                    await saveNodePolicyFn({
                      data: { id: t.id, set: { agentPin: all.version }, unset: [] },
                    }).catch((e: unknown) => {
                      throw new Error(`${t.name} was not asked. ${errorText(e)}`)
                    })
                },
                { notice: `Asked ${all.targets.map((t) => t.name).join(', ')}.` },
              )
            }
          >
            {busy ? 'Asking them' : `Update all to ${name(all.version)}`}
          </Button>
          <span className="text-ui text-muted-foreground">
            {all.targets.map((t) => t.name).join(', ')}
          </span>
        </div>
      )}
      {error !== null && <Wrong>{error}</Wrong>}
      {notice !== null && <p className="m-0 text-ui text-muted-foreground">{notice}</p>}
    </Details>
  )
}
