import { useRouter } from '@tanstack/react-router'
import { useState } from 'react'
import { accessoryOf } from '../../../lib/agent/accessory'
import { called } from '../../../lib/agent/updates'
import { client } from '../../../lib/client'
import type { Machine, MachinesData } from '../../../lib/dashboard/machines'
import { num } from '../../../lib/format'
import { osName } from '../../../lib/os-name'
import type { Phone } from '../../../lib/phones'
import type { NodeRow } from '../../../lib/repo/nodes'
import { fetchMachinesFn, forgetNodeFn } from '../../../server/nodes'
import { Ago } from '../../ago'
import { usePoll } from '../../poll'
import { deviceTo } from '../../shell/open'
import { Button } from '../../ui/button'
import { useAction } from '../../use-action'
import { AccessRows, NoList, usePaired } from '../access'
import { BelongsFirst, NotHeard } from '../belongs'
import { Details, Fold, type LineRow, Lines, Nothing, OpenRow, Setting, Wrong } from '../kit'
import { State } from '../overview'
import { DevicePhoto } from '../photo'
import { AddPhone } from './add-phone'
import { AppCode } from './app-code'
import { Approve } from './approve'
import { Install } from './install'
import { LetAppIn } from './let-app-in'
import { Meet, useMeeting } from './meet'
import { RotateKey, RotationState } from './rotate'
import { SessionHostRestart, sessionHostRow } from './session-host'

// Who may come in and how. All join by one code (meet.tsx) where the home has a meeting server.
// Without it a computer asks with one line and waits here with six digits, and a phone, or the app
// on a computer, uses a code of its own. Each is let in with an owner's password.

/** Who waits, and who is here: what moves while one joins. */
const standing = (d: MachinesData) =>
  JSON.stringify(
    d.machines.map((m) => [
      m.node?.id ?? m.pending?.id,
      m.node?.state,
      m.node?.connected,
      m.pending?.pairing_code,
    ]),
  )

const PATH = '/computers/manage'

export function Manage({ d, app = null }: { d: MachinesData; app?: string | null }) {
  const router = useRouter()
  // Read again only when somebody came or went, so an open form is left be.
  usePoll(
    async () => {
      const next = await fetchMachinesFn().catch(() => null)
      if (next !== null && standing(next) !== standing(d)) await router.invalidate()
    },
    4000,
    true,
  )
  const paired = usePaired()
  // An app of this computer asks to be let in; `byHand` once its link did not open it.
  const [byHand, setByHand] = useState(false)
  const asking = app !== null && !byHand
  const waiting = d.machines.filter((m) => m.pending !== null)
  return (
    <>
      {asking && (
        <>
          <NoList why={paired.why} path={`${PATH}?app=${encodeURIComponent(app)}`} />
          {paired.list !== null && (
            <LetAppIn
              app={app}
              joining={paired.list.joining}
              onChanged={paired.load}
              onByHand={() => setByHand(true)}
            />
          )}
        </>
      )}
      {waiting.map((m) => (
        <Waiting key={m.pending?.id} m={m} d={d} />
      ))}
      {!asking && <Add d={d} paired={paired} />}
      <BelongsFirst who={d.who} />
      {d.listError !== null && <Wrong>The list could not be read: {d.listError}</Wrong>}
      <NotHeard who={d.who} />
      <Joined d={d} phones={paired.list?.phones ?? null} />
      <Rest d={d} paired={paired} />
      <Unanswered d={d} />
      <Door d={d} />
    </>
  )
}

/** By a code, where the home has one; else, and folded under it, by the ways that need none. */
function Add({ d, paired }: { d: MachinesData; paired: ReturnType<typeof usePaired> }) {
  const { m, set } = useMeeting(paired.why !== 'owner')
  const joining = paired.list?.joining?.state
  const ways = (
    <div className="grid gap-x-14 gap-y-11 @min-[56rem]/page:grid-cols-2">
      <section data-place="computers/manage#A computer" className="min-w-0">
        <h2 className="m-0 mb-1 text-section">A computer</h2>
        <Install controller={d.controller} />
      </section>
      <section data-place="computers/manage#A phone or tablet" className="min-w-0">
        <h2 className="m-0 mb-1 text-section">A phone, or the app</h2>
        <p className="m-0 mb-4 text-body text-muted-foreground">
          Its key is made on it and never leaves it.
        </p>
        <NoList why={paired.why} path={PATH} />
        {paired.list !== null && (
          <AddPhone
            tunnels={paired.list.tunnels}
            joining={paired.list.joining}
            people={paired.people}
            onChanged={paired.load}
          />
        )}
      </section>
    </div>
  )
  const folded = (
    <Fold
      title="Add one without a code"
      className="mb-11"
      open={joining === 'open' || joining === 'waiting' || joining === 'approved'}
    >
      <div className="mt-4">{ways}</div>
    </Fold>
  )
  const plain = <div className="mb-11">{ways}</div>
  if (client.computer !== null)
    return <AppCode computer={client.computer} on={folded} off={plain} />
  if (m === null || !m.on) return plain
  return (
    <>
      <Meet now={m.now} set={set} />
      {folded}
    </>
  )
}

function Waiting({ m, d }: { m: Machine; d: MachinesData }) {
  const p = m.pending
  if (p === null) return null
  const key = d.controller.reachable ? d.controller.fingerprint : null
  return (
    <section
      className="mb-11 flex flex-wrap items-start gap-6 rounded-2xl bg-raised p-6 max-rail:p-5"
      data-place="computers/manage#Wants to join"
    >
      <DevicePhoto os={p.os ?? ''} className="size-24 max-rail:size-16" />
      <div className="flex min-w-56 flex-1 flex-col gap-4">
        <div>
          <h2 className="m-0 text-section">{p.hostname ?? 'A computer'} wants to join</h2>
          <p className="m-0 text-ui text-muted-foreground">
            {[
              osName(p.os),
              p.lan_ip,
              p.agent_version === null ? null : `Daedalus ${p.agent_version}`,
            ]
              .filter((x) => x !== null && x !== '')
              .join(', ')}
            {p.since !== null && (
              <>
                , asked <Ago at={p.since} />
              </>
            )}
          </p>
        </div>
        {p.pairing_code === null ? (
          <Lines
            rows={[
              { k: 'Its key', code: p.fingerprint },
              { k: 'Your home’s key', code: key },
            ]}
          />
        ) : null}
        <Approve p={p} />
      </div>
    </section>
  )
}

/** A name on the network, without what a Mac puts after it at home. */
const plainName = (name: string) => name.toLowerCase().replace(/\.(local|lan|home)$/, '')

/** A computer joins by its service; the app on it signs in for itself, with a key of its own. */
function appOf(n: NodeRow, phones: Phone[] | null): string {
  if (phones === null || n.light) return ''
  const its = phones.find((p) => !p.leaving && plainName(p.name) === plainName(n.hostname))
  return its === undefined
    ? '. Its app is not signed in'
    : `. Its app is signed in as ${its.username}`
}

function Joined({ d, phones }: { d: MachinesData; phones: Phone[] | null }) {
  const here = d.machines.flatMap((m) => (m.node?.state === 'approved' ? [m.node] : []))
  if (here.length === 0) return null
  return (
    <Details
      title="Joined"
      place="computers/manage#Joined"
      note={`${num(here.length)}, each with a key of its own`}
    >
      <ul className="m-0 list-none p-0">
        {here.map((n) => {
          const watch = accessoryOf(n)
          return (
            <OpenRow
              key={n.id}
              to={deviceTo(n.id, 'settings')}
              name={n.name}
              sub={
                <>
                  {osName(n.os)}
                  {watch !== null && `, with ${watch.name}`}
                  {n.approvedBy !== null && `, joined by ${n.approvedBy}`}
                  {appOf(n, phones)}
                </>
              }
              side={n.approvedAt !== null && <Ago at={n.approvedAt} />}
            />
          )
        })}
      </ul>
    </Details>
  )
}

/** Ended, or joined and not heard yet: they have no page to be ended on. */
function Rest({ d, paired }: { d: MachinesData; paired: ReturnType<typeof usePaired> }) {
  const ended = d.machines.flatMap((m) =>
    m.node !== null && m.node.state !== 'approved' ? [m.node] : [],
  )
  const known = new Set(d.machines.map((m) => m.node?.id))
  const alone = (paired.list?.phones ?? []).filter((p) => p.leaving || !known.has(p.node))
  const computers = new Set(d.machines.flatMap((m) => (m.node ? [plainName(m.node.hostname)] : [])))
  const ofOne = (p: Phone) => !p.leaving && computers.has(plainName(p.name))
  const apps = alone.filter(ofOne)
  const silent = alone.filter((p) => !ofOne(p))
  return (
    <>
      {apps.length > 0 && (
        <Details
          title="Signed in"
          place="computers/manage#Signed in"
          note="The app on a computer, with your whole home in it"
        >
          <Paired phones={apps} paired={paired} />
        </Details>
      )}
      {silent.length > 0 && (
        <Details
          title="Not used yet"
          place="computers/manage#Not used yet"
          note="Or on their way out"
        >
          <Paired phones={silent} paired={paired} />
        </Details>
      )}
      {ended.length > 0 && (
        <Details
          title="Access ended"
          place="computers/manage#Access ended"
          note="Your home turns them away"
        >
          <div>
            {ended.map((n) => (
              <Ended key={n.id} n={n} />
            ))}
          </div>
        </Details>
      )}
    </>
  )
}

function Paired({ phones, paired }: { phones: Phone[]; paired: ReturnType<typeof usePaired> }) {
  return phones.map((p) => (
    <div key={p.id}>
      <p className="m-0 text-body font-semibold">
        {p.name} <span className="font-normal text-muted-foreground">of {p.username}</span>
      </p>
      <AccessRows p={p} name={p.name} onChanged={paired.load} />
    </div>
  ))
}

function Ended({ n }: { n: NodeRow }) {
  const { run, busy, error } = useAction()
  return (
    <Setting
      name={n.name}
      what={n.revokedAt !== null && <Ago at={n.revokedAt} />}
      wrong={error ?? undefined}
    >
      <Button
        size="sm"
        variant="outline"
        disabled={busy}
        onClick={() => run(() => forgetNodeFn({ data: { id: n.id } }))}
      >
        {busy ? 'Forgetting it' : 'Forget'}
      </Button>
    </Setting>
  )
}

/** A run's target by its name. */
function nameOf(d: MachinesData, target: string): string {
  if (target === 'box') return 'your home'
  const m = d.machines.find((x) => (x.node?.id ?? x.pending?.id) === target)
  return m?.node?.name ?? m?.pending?.hostname ?? target
}

function Unanswered({ d }: { d: MachinesData }) {
  if (d.unknownRuns.length === 0) return null
  return (
    <Details
      title="No answer came"
      place="computers/manage#No answer came"
      note="Look there, and ask again if it is needed"
    >
      <Lines
        rows={d.unknownRuns.map((r) => ({
          id: `${r.operation}${r.target}${r.since}`,
          k: r.operation,
          v: nameOf(d, r.target),
          sub: (
            <>
              Asked by {r.by}
              {r.since !== '' && (
                <>
                  , <Ago at={r.since} />
                </>
              )}
              . It may or may not have happened, and is never sent again by itself.
            </>
          ),
        }))}
      />
    </Details>
  )
}

/** Where devices knock, and the key they know the server by. */
function Door({ d }: { d: MachinesData }) {
  const { controller: c, sync, sessionHost } = d
  if (!c.reachable)
    return (
      <Details title="Your home’s side" place="computers/manage#Your home’s side">
        <Wrong>It does not answer phones and computers now: {c.error}</Wrong>
        <Nothing>What is changed here reaches them when it does.</Nothing>
      </Details>
    )
  const rows: LineRow[] = [
    {
      k: 'Computers connect to',
      ...(c.address === null ? { v: 'Nothing listens' } : { code: c.address }),
    },
    { k: 'Its key', code: c.fingerprint },
    ...(c.rotation === null
      ? []
      : [{ k: 'Its key is changing', v: <RotationState r={c.rotation} /> }]),
    { k: 'Daedalus', v: called(c.version) },
    ...(sessionHost === null ? [] : [sessionHostRow(sessionHost)]),
    {
      k: 'Computers it lets in',
      v:
        sync === null ? (
          'Not told since it started'
        ) : sync.error !== null ? (
          <State dot="bad">Not told</State>
        ) : (
          <>
            {num(sync.sent.length)}, told <Ago at={sync.at} />
          </>
        ),
      ...(sync?.error != null
        ? { sub: sync.error }
        : (sync?.skipped.length ?? 0) > 0
          ? { sub: `${num(sync?.skipped.length ?? 0)} left out` }
          : {}),
    },
  ]
  return (
    <Details title="Your home’s side" place="computers/manage#Your home’s side">
      <Lines rows={rows} />
      <div className="flex flex-wrap items-start gap-2">
        <RotateKey rotating={c.rotation !== null} />
        {sessionHost !== null && <SessionHostRestart line={sessionHost} />}
      </div>
    </Details>
  )
}
