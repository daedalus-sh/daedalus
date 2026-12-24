import { createFileRoute, type NavigateOptions } from '@tanstack/react-router'
import { Globe, KeyRound, ShieldCheck } from 'lucide-react'
import { GuardedAwait } from '../components/error'
import { useWaiting } from '../components/home/reads'
import { Face, NoRows, Row, Rows } from '../components/home/rows'
import { WaitingRows } from '../components/home/waiting'
import { PlaceHead } from '../components/place-head'
import { useNow } from '../components/poll'
import { useModules } from '../components/tab-status'
import { EMPTY } from '../components/tokens'
import { Section } from '../components/viz'
import type { Ending } from '../host/controller/generated'
import { dayOf, ownerTo, plainNames, WAITS } from '../lib/home'
import { allPages } from '../lib/places'
import { fetchDates } from '../server/runs'

// Everything that waits for the owner, by how soon, and what renews without them.

export const Route = createFileRoute('/waiting')({
  loader: () => ({ dates: fetchDates() }),
  component: WaitingPage,
})

function WaitingPage() {
  const { dates } = Route.useLoaderData()
  const { value, failed } = useWaiting()
  const things = value?.things ?? []
  return (
    <>
      <PlaceHead page="/waiting">
        {value !== null &&
          (things.length === 0
            ? 'Nothing'
            : `${String(things.length)} ${things.length === 1 ? 'thing' : 'things'}`)}
      </PlaceHead>
      <div className="flex flex-col gap-11">
        {value === null && <NoRows failed={failed} />}
        {value !== null && things.length === 0 && <p className={EMPTY}>Nothing waits for you.</p>}
        {WAITS.map(({ title, kinds }) => {
          const here = things.filter((w) => kinds.includes(w.kind))
          return (
            here.length > 0 && (
              <Section key={title} title={title} place={`home/waiting#${title}`}>
                <WaitingRows things={here} />
              </Section>
            )
          )
        })}
        {value !== null && value.unread.length > 0 && (
          <p className="m-0 text-muted-foreground text-ui">
            Not all of it could be read now, so something may be missing here.
          </p>
        )}
        <GuardedAwait resetKey="waiting" slot="dates" promise={dates} fallback={null}>
          {(d) => <Renews dates={d.dates.filter((e) => e.byItself === true)} />}
        </GuardedAwait>
      </div>
    </>
  )
}

const ICON = { domain: Globe, certificate: ShieldCheck, key: KeyRound, vpn: KeyRound }
const KIND = { domain: 'Domain', certificate: 'Certificate', key: 'Key', vpn: 'VPN' }

function Renews({ dates }: { dates: readonly Ending[] }) {
  const modules = useModules()
  const now = useNow(false) ?? Date.now()
  if (dates.length === 0) return null
  const page = (key: string): NavigateOptions | null =>
    allPages(modules).find((p) => p.key === key)?.to ?? null
  return (
    <Section
      title="Renews by itself"
      note="One that did not is listed above, 21 days before it ends."
      place="home/waiting#Renews by itself"
    >
      <Rows label="Renews by itself">
        {dates.map((e) => (
          <Row
            key={`${e.kind} ${e.name}`}
            to={
              e.kind === 'domain'
                ? page('network/dns')
                : e.kind === 'certificate'
                  ? page('network/proxy')
                  : ownerTo(e.owner, modules)
            }
            face={<Face owner={e.owner} icon={ICON[e.kind]} />}
            name={plainNames(e.name)}
            what={e.note === null ? KIND[e.kind] : `${KIND[e.kind]}, ${e.note}`}
            value={e.endsAt === null ? 'No date' : dayOf(e.endsAt, now)}
          />
        ))}
      </Rows>
    </Section>
  )
}
