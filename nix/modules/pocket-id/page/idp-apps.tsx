// Signing in: the apps that ask Pocket ID who you are, and who opened each.

import { SidePanel } from '@daedalus/ui/components/parts'
import { PanelFacts, PanelPart } from '@daedalus/ui/components/settings/side-panel'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW,
  TABLE_ROW_LINK,
  TableMore,
} from '@daedalus/ui/components/table'
import { Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { num } from '@daedalus/ui/lib/format'
import type { IdpData } from '@daedalus/ui/modules/home/data/signin'
import { useState } from 'react'
import { NOTE } from './idp-boards'

type Client = IdpData['clients'][number]

/** How many the table shows before it is asked for the rest: the last ones opened come first. */
const SHOWN = 7

const GRID =
  'grid items-center gap-x-6 grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_6rem_8rem] @max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto]'
const WIDE = '@max-[40rem]/table:hidden'

/** What is not usual about an app's way in; most have nothing to say. */
function says(c: Client): string {
  return [
    ...(c.role === 'gate' ? ['The door before the app'] : []),
    ...(c.role === 'app' ? ["The app's own sign-in"] : []),
    ...(c.restricted ? [] : ['Open to every account']),
  ].join(', ')
}

const opened = (c: Client) => num(c.used)

export function AppsSection({ d }: { d: IdpData }) {
  const [all, setAll] = useState(false)
  const [at, setAt] = useState<string | null>(null)
  const shown = all ? d.clients : d.clients.slice(0, SHOWN)
  const index = d.clients.findIndex((c) => c.id === at)
  const open = d.clients[index]
  const never = d.clients.filter((c) => c.used === 0).length
  const shared = [...new Set(d.clients.filter((c) => c.sharesHost).map((c) => c.host ?? c.name))]
  return (
    <Section
      title="What asks who you are"
      place="settings/people/pocket-id#Applications"
      aside={
        never === 0 ? undefined : `${num(never)} of ${num(d.clients.length)} not opened lately`
      }
    >
      <ul className={TABLE}>
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>App</span>
          <span className={WIDE} />
          <span className={cn(WIDE, 'text-right')}>{`In ${String(d.window.days)} days`}</span>
          <span className="text-right">Last</span>
        </li>
        {shown.map((c) => (
          <li
            key={c.id}
            className={cn(GRID, TABLE_ROW, TABLE_ROW_LINK, c.id === at && 'before:bg-selected')}
          >
            <span className="min-w-0">
              <button
                type="button"
                aria-expanded={c.id === at}
                onClick={() => setAt(c.id === at ? null : c.id)}
                className={cn(
                  CELL_NAME,
                  'max-w-full cursor-pointer border-0 bg-transparent p-0 text-left outline-none after:absolute after:-inset-x-3 after:inset-y-0 after:rounded-lg focus-visible:after:ring-2 focus-visible:after:ring-ring',
                )}
              >
                {c.name}
              </button>
              <span className={cn(CELL_SUB, 'hidden @max-[40rem]/table:block')}>
                {[
                  ...(c.used === 0
                    ? []
                    : [`Opened ${num(c.used)}${c.used === 1 ? ' time' : ' times'}`]),
                  says(c),
                ]
                  .filter(Boolean)
                  .join(', ')}
              </span>
            </span>
            <span className={cn(CELL_QUIET, WIDE, 'truncate')}>{says(c)}</span>
            <span
              className={cn(WIDE, 'text-right text-ui tabular-nums', c.used === 0 && CELL_QUIET)}
            >
              {opened(c)}
            </span>
            <span className={cn(CELL_QUIET, 'text-right')}>{c.lastAgo ?? 'Not lately'}</span>
          </li>
        ))}
        {d.clients.length > SHOWN && (
          <TableMore
            open={all}
            onToggle={() => setAll(!all)}
            more={`Show all ${num(d.clients.length)}`}
            less="Only the last ones"
          />
        )}
      </ul>
      {shared.length > 0 && (
        <p className={NOTE}>
          {shared.join(', ')} {shared.length === 1 ? 'is' : 'are'} here twice on purpose: once for
          the door before the app, once for the app&rsquo;s own sign-in. Both have one name, so what
          was opened is counted together.
        </p>
      )}
      {open !== undefined && (
        <AppPanel
          c={open}
          days={d.window.days}
          onClose={() => setAt(null)}
          onStep={(by) => {
            const next = shown[index + by]
            if (next !== undefined) setAt(next.id)
          }}
        />
      )}
    </Section>
  )
}

function AppPanel({
  c,
  days,
  onClose,
  onStep,
}: {
  c: Client
  days: number
  onClose: () => void
  onStep: (by: 1 | -1) => void
}) {
  return (
    <SidePanel
      over="Asks who you are"
      title={c.name}
      {...(c.host === null ? {} : { state: c.host })}
      onClose={onClose}
      onStep={onStep}
    >
      <PanelPart>
        <PanelFacts
          rows={[
            { k: `Opened in ${String(days)} days`, v: opened(c) },
            { k: 'Last', v: c.lastAgo ?? `Not in ${String(days)} days` },
            { k: 'Who may', v: c.restricted ? 'Named groups' : 'Every account' },
            ...(c.role === null
              ? []
              : [
                  {
                    k: 'Used by',
                    v: c.role === 'gate' ? 'The door before the app' : "The app's own sign-in",
                  },
                ]),
          ]}
        />
      </PanelPart>
      <PanelPart title="Who opened it">
        {c.opens.length === 0 ? (
          <p className={NOTE}>Nobody lately. It still works.</p>
        ) : (
          <ul className={TABLE}>
            {c.opens.map((o) => (
              <li key={o.id} className={cn(TABLE_ROW, 'flex items-center gap-4')}>
                <span className="min-w-0 flex-1">
                  <span className={cn(CELL_NAME, 'block')}>{o.username}</span>
                  <span className={cn(CELL_SUB, 'block')}>
                    {o.device}
                    {o.consent && ', agreed again'}
                  </span>
                </span>
                <span className={CELL_QUIET}>{o.ago}</span>
              </li>
            ))}
          </ul>
        )}
        {c.used > c.opens.length && (
          <p className={cn(NOTE, 'mt-3')}>
            The last {num(c.opens.length)} of {num(c.used)}. The rest are in Pocket ID.
          </p>
        )}
      </PanelPart>
    </SidePanel>
  )
}
