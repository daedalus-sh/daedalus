import { ArrowDownToLine, RotateCw } from 'lucide-react'
import type { Happened, Owner } from '../../host/controller/generated'
import { lineOf, whenOf } from '../../lib/home'
import type { UpdatesData } from '../../modules/system/data/updates'
import { fetchActivity } from '../../server/runs'
import { NoRows, Row, Rows } from '../home/rows'
import { ImageRow } from '../image-row'
import { live } from '../live'
import { useNow } from '../poll'
import { TABLE } from '../table'
import { Section } from '../viz'

/** The last two hundred things that happened: a service's own are picked from it. */
const useLong = live(() => fetchActivity({ data: { limit: 200 } }), 60_000)

/** The versions a service runs, each with what is newer, its notes and the way to update it. */
export function Versions({ d, containers }: { d: UpdatesData; containers: readonly string[] }) {
  // What it is built from belongs to it as its containers do.
  const keys = new Set(
    d.groups.flatMap((g) =>
      g.members.some((k) => k.startsWith('c:') && containers.includes(k.slice(2))) ? g.members : [],
    ),
  )
  const mine = [
    ...d.rows.filter((r) => containers.includes(r.container)),
    ...d.manual.filter((r) => keys.has(`m:${r.container}`)),
  ]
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

const owned = (e: Happened, owner: Owner, containers: readonly string[] | null) =>
  e.about.some(
    (a) =>
      (a.owner?.kind === owner.kind &&
        a.owner.id === owner.id &&
        (containers === null || containers.some((c) => a.name.includes(c)))) ||
      (containers !== null && containers.includes(a.name)),
  )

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
  const mine = value?.events.filter((e) => owned(e, owner, containers))
  return (
    <Section title="What happened">
      {mine === undefined ? (
        <NoRows failed={failed} />
      ) : mine.length === 0 ? (
        <p className="m-0 text-muted-foreground">Nothing lately.</p>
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
                name={lineOf(e).what}
                what={[e.about.map((a) => a.name).join(', '), e.who?.name]
                  .filter((x) => x !== undefined && x !== '')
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
