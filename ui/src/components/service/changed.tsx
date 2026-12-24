import { ArrowDownToLine, RotateCw } from 'lucide-react'
import type { Happened, Owner } from '../../host/controller/generated'
import type { UpdateRow } from '../../lib/dashboard/update-rows'
import { whatOf, whenOf, whoSaid } from '../../lib/home'
import type { UpdatesData } from '../../modules/system/data/updates'
import { fetchActivity } from '../../server/runs'
import { NoRows, Row, Rows } from '../home/rows'
import { ImageRow } from '../image-row'
import { live } from '../live'
import { useNow } from '../poll'
import { TABLE } from '../table'
import { EMPTY } from '../tokens'
import { Section } from '../viz'

/** The last two hundred things that happened: a service's own are picked from it. */
export const useLong = live(() => fetchActivity({ data: { limit: 200 } }), 60_000)

/** The versions a service runs, each with what is newer, its notes and the way to update it. */
export function Versions({ d, containers }: { d: UpdatesData; containers: readonly string[] }) {
  const mine = versionsOf(d, containers)
  if (mine.length === 0) return null
  return (
    <Section title={mine.length === 1 ? 'Version' : 'Versions'}>
      <ul className={TABLE}>
        {mine.map((r) => (
          <ImageRow key={r.container} r={r} status={d.status} table="row" />
        ))}
      </ul>
    </Section>
  )
}

export function versionsOf(d: UpdatesData, containers: readonly string[]): UpdateRow[] {
  const mine = (k: string) => containers.includes(k.slice(2))
  // What it is built from belongs to it as its containers do. A group may hold
  // the parts of others: then only what carries its name.
  const keys = new Set(
    d.groups.flatMap((g) => {
      const run = g.members.filter((k) => k.startsWith('c:'))
      return run.length > 0 && run.every(mine) ? g.members : []
    }),
  )
  return [
    ...d.rows.filter((r) => containers.includes(r.container)),
    ...d.manual.filter(
      (r) =>
        keys.has(`m:${r.container}`) ||
        containers.some((c) => `-${r.container}-`.includes(`-${c}-`)),
    ),
  ].sort((a, b) => rank(a.container, containers) - rank(b.container, containers))
}

/** Its own first, then what stands beside it: the shorter name is the thing itself. */
const rank = (name: string, containers: readonly string[]): number =>
  name.length + (containers.includes(name) ? 0 : 100) + (/netns|status/.test(name) ? 200 : 0)

/** What of it is about this one: of an update of five, its own. Null when nothing is. */
export function ownPart(
  e: Happened,
  owner: Owner,
  containers: readonly string[] | null,
): Happened | null {
  const about = e.about.filter(
    (a) =>
      (a.owner?.kind === owner.kind &&
        a.owner.id === owner.id &&
        (containers === null || containers.some((c) => a.name.includes(c)))) ||
      containers?.includes(a.name),
  )
  return about.length === 0 ? null : { ...e, about }
}

/** What happened to it: updates, restarts, settings. */
export function Past({
  owner,
  containers,
}: {
  owner: Owner
  /** Only what is about these, where its module holds others too. */
  containers: readonly string[] | null
}) {
  const { value, failed } = useLong()
  const now = useNow(false) ?? Date.now()
  const mine = value?.events.flatMap((e) => ownPart(e, owner, containers) ?? [])
  return (
    <Section title="What happened">
      {mine === undefined ? (
        <NoRows failed={failed} />
      ) : mine.length === 0 ? (
        <p className={EMPTY}>Nothing lately.</p>
      ) : (
        <Rows label="What happened">
          {mine.map((e) => {
            const Icon = e.kind === 'update' ? ArrowDownToLine : RotateCw
            return (
              <Row
                key={`${e.kind} ${String(e.at)} ${e.id ?? ''}`}
                face={
                  <Icon className="size-4 flex-none text-muted-foreground" aria-hidden="true" />
                }
                name={whatOf(e)}
                what={[
                  e.about.map((a) => a.name).join(', '),
                  e.who === null ? '' : whoSaid(e.who.name),
                ]
                  .filter((x) => x !== '')
                  .join(', by ')}
                {...(e.why === null ? {} : { more: e.why })}
                value={whenOf(e.at, now)}
              />
            )
          })}
        </Rows>
      )}
    </Section>
  )
}
