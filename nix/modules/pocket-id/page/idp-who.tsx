// Signing in: who has an account, the groups, and the devices people sign in from.

import { Letter, StateWord } from '@daedalus/ui/components/settings/parts'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW,
} from '@daedalus/ui/components/table'
import { Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { num } from '@daedalus/ui/lib/format'
import type { IdpData } from '@daedalus/ui/modules/home/data/signin'
import { NOTE } from './idp-boards'

const ACCOUNT =
  'grid items-center gap-x-6 grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_6rem_8rem] @max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto]'
const WIDE = '@max-[40rem]/table:hidden'
const PAIR = 'grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-6'
const DEVICE = 'grid grid-cols-[minmax(0,1fr)_3rem_5rem] items-center gap-x-4'

const SIGNUPS: Record<string, string> = {
  disabled: 'Nobody can make an account alone',
  withToken: 'Only with an invitation from you',
  open: 'Anybody can make an account',
}

export function AccountsSection({ d }: { d: IdpData }) {
  return (
    <Section title="Who has an account" place="settings/people/pocket-id#Accounts">
      <ul className={TABLE}>
        <li className={cn(ACCOUNT, TABLE_HEAD)}>
          <span>Name</span>
          <span className={WIDE}>Groups</span>
          <span className={cn(WIDE, 'text-right')}>{`In ${String(d.window.days)} days`}</span>
          <span className="text-right">Last</span>
        </li>
        {d.users.map((u) => {
          const name = u.displayName === '' ? u.username : u.displayName
          const what = u.service ? 'Daedalus, to read this page' : u.admin ? 'Runs Pocket ID' : ''
          return (
            <li key={u.username} className={cn(ACCOUNT, TABLE_ROW)}>
              <span className="flex min-w-0 items-center gap-3">
                <Letter name={name} size={28} />
                <span className="min-w-0">
                  <span className={cn(CELL_NAME, 'block')}>{name}</span>
                  {what !== '' && <span className={cn(CELL_SUB, 'block')}>{what}</span>}
                </span>
                {u.disabled && <StateWord state="bad">Switched off</StateWord>}
              </span>
              <span className={cn(CELL_QUIET, WIDE)}>{u.groups.join(', ') || 'None'}</span>
              <span className={cn(CELL_QUIET, WIDE, 'text-right')}>{num(u.signIns)}</span>
              <span className={cn(CELL_QUIET, 'text-right')}>
                {u.service ? 'Uses a key' : (u.lastSignInAgo ?? 'Not lately')}
              </span>
            </li>
          )
        })}
      </ul>
      <p className={NOTE}>
        {d.signups === null
          ? 'Whether others can make an account is not known.'
          : `${SIGNUPS[d.signups] ?? `New accounts: ${d.signups}`}.`}
      </p>
    </Section>
  )
}

export function GroupsSection({ d }: { d: IdpData }) {
  return (
    <Section title="Groups" place="settings/people/pocket-id#Groups">
      {d.groups.length === 0 ? (
        <p className={NOTE}>There are none.</p>
      ) : (
        <ul className={TABLE}>
          <li className={cn(PAIR, TABLE_HEAD)}>
            <span>Group</span>
            <span className="text-right">People</span>
          </li>
          {d.groups.map((g) => (
            <li key={g.name} className={cn(PAIR, TABLE_ROW)}>
              <span className={CELL_NAME}>{g.name}</span>
              <span className={CELL_QUIET}>{g.members === 0 ? 'Nobody' : num(g.members)}</span>
            </li>
          ))}
        </ul>
      )}
      <p className={NOTE}>An app can be for one group. With nobody in it, nobody gets in.</p>
    </Section>
  )
}

export function DevicesSection({ d }: { d: IdpData }) {
  return (
    <Section title="From where" place="settings/people/pocket-id#Devices">
      {d.devices.length === 0 ? (
        <p className={NOTE}>Nobody signed in lately.</p>
      ) : (
        <ul className={TABLE}>
          <li className={cn(DEVICE, TABLE_HEAD)}>
            <span>From</span>
            <span className="text-right">Times</span>
            <span className="text-right">Last</span>
          </li>
          {d.devices.map((v) => (
            <li key={v.name} className={cn(DEVICE, TABLE_ROW)}>
              <span className="text-ui font-semibold [overflow-wrap:anywhere]">{v.name}</span>
              <span className={cn(CELL_QUIET, 'text-right')}>{num(v.signIns)}</span>
              <span className={cn(CELL_QUIET, 'text-right')}>{v.lastAgo}</span>
            </li>
          ))}
        </ul>
      )}
      <p className={NOTE}>A phone or computer you do not know is the thing to look for.</p>
    </Section>
  )
}
