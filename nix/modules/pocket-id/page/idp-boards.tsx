// Signing in: how much it is used, the apps set up against the apps it knows, and the logs.

import { LogDetails, ServiceLogs } from '@daedalus/ui/components/logs'
import { StateWord } from '@daedalus/ui/components/settings/parts'
import { CELL_MONO, CELL_NAME, TABLE } from '@daedalus/ui/components/table'
import { AXIS } from '@daedalus/ui/components/tokens'
import { Columns, Measures, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { num } from '@daedalus/ui/lib/format'
import type { IdpData } from '@daedalus/ui/modules/home/data/signin'
import type { ReactNode } from 'react'

export const NOTE = 'm-0 max-w-[44rem] text-ui text-muted-foreground'

export function SigningInSection({ d }: { d: IdpData }) {
  const w = d.window
  const first = d.daily[0]
  const last = d.daily[d.daily.length - 1]
  const saved = w.authorizations - w.signIns
  return (
    <Section
      title="How much it is used"
      place="settings/people/pocket-id#Signing in"
      aside={`Last ${String(w.days)} days`}
    >
      <Measures
        items={[
          { k: 'Signed in', v: num(w.signIns) },
          { k: 'Apps opened', v: num(w.authorizations) },
          { k: 'Asked to agree again', v: num(w.consents) },
          { k: 'People', v: num(w.people) },
        ]}
      />
      <Columns
        points={d.daily.map((p) => ({
          label: p.date.slice(5),
          value: p.authorizations,
          display: `${num(p.authorizations)} ${p.authorizations === 1 ? 'app' : 'apps'} opened`,
        }))}
        tone="muted"
        height={120}
        empty="Nobody signed in"
      />
      {first !== undefined && (
        <p className={AXIS}>
          <span>{first.date.slice(5)}</span>
          <span>Apps opened each day</span>
          <span>{last?.date.slice(5)}</span>
        </p>
      )}
      <p className={NOTE}>
        {saved > 0 && `${num(saved)} times an app opened without asking you to sign in. `}
        Every rebuild sets the apps up again, and then each asks you to agree once more.
        {d.truncated && ' There is more than was read here, so these are the least it can be.'}
      </p>
    </Section>
  )
}

/** The apps the server sets up, against the ones Pocket ID knows. */
export function DeclaredSection({ d }: { d: IdpData }) {
  const { available, declared, orphans, unsynced } = d.nix
  return (
    <Section title="Set up against real" place="settings/people/pocket-id#Declared vs live">
      {!available ? (
        <p className={NOTE}>
          The list of what is set up is not there yet (/export/sso.json), so nothing can be
          compared.
        </p>
      ) : (
        <>
          <ul className={TABLE}>
            <Compared
              name="Agree"
              note={`${num(declared)} set up on the home computer, ${num(d.clients.length)} known to Pocket ID`}
            >
              <StateWord state="ok">{num(declared - unsynced.length)}</StateWord>
            </Compared>
            <Compared
              name="Left over"
              note="Pocket ID lets people in to these, but your home does not set them up: an app that is gone, or one you added by hand. Only you can remove them, in Pocket ID"
              rows={orphans}
            >
              <Count n={orphans.length} />
            </Compared>
            <Compared
              name="Missing"
              note="Set up, but Pocket ID does not know it yet. If it stays, the log below says why"
              rows={unsynced}
            >
              <Count n={unsynced.length} />
            </Compared>
          </ul>
        </>
      )}
    </Section>
  )
}

const Count = ({ n }: { n: number }) =>
  n === 0 ? (
    <span className="text-ui text-muted-foreground">None</span>
  ) : (
    <StateWord state="warn">{num(n)}</StateWord>
  )

function Compared({
  name,
  note,
  rows = [],
  children,
}: {
  name: string
  note: string
  rows?: { id: string; name: string }[]
  children: ReactNode
}) {
  return (
    <li className="flex items-start gap-6 border-border border-t py-3 first:border-t-0">
      <div className="min-w-0 flex-1">
        <span className={CELL_NAME}>{name}</span>
        <p className={NOTE}>{note}</p>
        {rows.length > 0 && (
          <ul className="m-0 mt-2 flex list-none flex-col gap-1 p-0">
            {rows.map((r) => (
              <li key={r.id} className="flex flex-wrap items-baseline gap-x-3 text-ui">
                {r.name}
                <span className={cn(CELL_MONO, 'whitespace-normal [overflow-wrap:anywhere]')}>
                  {r.id}
                </span>
              </li>
            ))}
          </ul>
        )}
      </div>
      <span className="flex-none">{children}</span>
    </li>
  )
}

export function LogsSection() {
  return (
    <Section title="Logs" place="settings/people/pocket-id#Logs">
      <ServiceLogs source={{ container: 'pocket-id' }} title="Pocket ID logs" />
      <LogDetails
        summary="Sets up the apps"
        source={{ unit: 'pocket-id-clients.service' }}
        title="pocket-id-clients"
        foot={
          <p className={NOTE}>
            Runs with every rebuild: tells Pocket ID each app, its addresses and who may open it. It
            adds and changes, and never removes. When an app sends you to a wrong address, look
            here.
          </p>
        }
      />
      <LogDetails
        summary="Makes each app's secret"
        source={{ unit: 'sso-client-secrets.service' }}
        title="sso-client-secrets"
        foot={
          <p className={NOTE}>
            Runs before it and makes the secret an app proves itself with. When one app suddenly
            cannot sign anybody in, look here.
          </p>
        }
      />
    </Section>
  )
}
