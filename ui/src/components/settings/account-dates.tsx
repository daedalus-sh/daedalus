import { Link } from '@tanstack/react-router'
import { useState } from 'react'
import { cn } from '../../lib/cn'
import type { EndingList } from '../../lib/operation-types'
import { LocalTime, Until } from '../ago'
import { SidePanel } from '../parts/panel'
import { useNow } from '../poll'
import { CELL_NAME, CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW, TableMore } from '../table'
import { Button } from '../ui/button'
import { Dot, Section } from '../viz'
import { More } from './parts'
import { NOTE_SHOWN, Pending } from './shared'
import { PanelFacts, PanelPart } from './side-panel'

// What ends one day: the address, certificates, keys and tokens, and how each is renewed. The server
// says only what it can see; the rest is named, not guessed.

type Ending = EndingList['dates'][number]

const KIND: Record<Ending['kind'], string> = {
  domain: 'Address',
  certificate: 'Certificate',
  key: 'Key',
  vpn: 'VPN key',
}
const FULL: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric', year: 'numeric' }
/** Someone has to do something, and soon. */
const SOON = 30 * 86_400

const GRID =
  'grid items-center gap-x-6 grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_8.5rem_6rem] @max-[44rem]/table:grid-cols-[minmax(0,1fr)_auto]'
const WIDE = '@max-[44rem]/table:hidden'

const renewed = (d: Ending) =>
  d.ends === 'never'
    ? 'Nobody has to'
    : d.byItself === true
      ? 'By itself'
      : d.byItself === false
        ? 'By you'
        : 'Not known'

/** Which account's panel holds the form that replaces this one. */
const ACCOUNT: Record<string, string> = {
  'Cloudflare token': 'cloudflare',
  'Vercel token': 'vercel',
  'GitHub App key': 'github',
}

function End({ d }: { d: Ending }) {
  if (d.ends === 'never') return 'Never'
  if (d.endsAt === null) return 'Not known'
  return <LocalTime at={d.endsAt * 1000} opts={FULL} />
}

export function Ends({
  list,
  onAccount,
}: {
  list: EndingList | null
  onAccount: (id: string) => void
}) {
  const [open, setOpen] = useState<string | null>(null)
  const [all, setAll] = useState(false)
  const now = useNow(false)
  const dates = list?.dates ?? []
  const never = dates.filter((d) => d.ends === 'never').length
  const shown = all ? dates : dates.filter((d) => d.ends !== 'never')
  const at = shown.findIndex((d) => d.name === open)
  const d = shown[at]
  const soon = (x: Ending) =>
    x.byItself !== true && x.endsAt !== null && now !== null && x.endsAt * 1000 - now < SOON * 1000
  return (
    <Section title="What ends" place="settings/accounts#Dates">
      <ul className={TABLE}>
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Name</span>
          <span className={WIDE}>Renewed</span>
          <span className="text-right">Ends</span>
          <span className={cn(WIDE, 'text-right')}>Left</span>
        </li>
        {list === null && (
          <li className={cn(GRID, TABLE_ROW)}>
            <Pending />
            <Pending className="ml-auto w-20" />
          </li>
        )}
        {shown.map((x) => (
          <li
            key={x.name}
            className={cn(
              GRID,
              TABLE_ROW,
              'before:-z-10 before:-inset-x-3 before:-inset-y-px before:absolute before:rounded-lg hover:before:bg-raised',
              open === x.name && 'before:bg-selected hover:before:bg-selected',
            )}
          >
            <span className="flex min-w-0 items-baseline gap-2.5">
              <button
                type="button"
                aria-expanded={open === x.name}
                className={cn(
                  CELL_NAME,
                  'cursor-pointer border-0 bg-transparent p-0 text-left after:absolute after:inset-0',
                )}
                onClick={() => setOpen(open === x.name ? null : x.name)}
              >
                {x.name}
              </button>
              <span className={cn(CELL_QUIET, WIDE)}>{KIND[x.kind]}</span>
            </span>
            <span className={cn(CELL_QUIET, WIDE)}>{renewed(x)}</span>
            <span className={cn(CELL_QUIET, 'text-right whitespace-nowrap')}>
              {soon(x) && <Dot state="warn" label="Soon" />} <End d={x} />
            </span>
            <span className={cn(CELL_QUIET, WIDE, 'text-right')}>
              {x.endsAt !== null && <Until at={x.endsAt * 1000} />}
            </span>
          </li>
        ))}
        {never > 0 && (
          <TableMore
            open={all}
            onToggle={() => setAll(!all)}
            more={`And ${String(never)} that never ${never === 1 ? 'ends' : 'end'}`}
            less="Only what ends"
          />
        )}
      </ul>
      {list !== null && list.unknown.length > 0 && (
        <div className="-mt-4">
          <More
            title={`${String(list.unknown.length)} more keep keys, and nothing here sees when those end`}
          >
            <p className={NOTE_SHOWN}>
              {new Intl.ListFormat('en', { type: 'conjunction' }).format(
                list.unknown.map((o) => o.name),
              )}
              .
            </p>
          </More>
        </div>
      )}
      {d !== undefined && (
        <SidePanel
          over={KIND[d.kind]}
          title={d.name}
          state={d.owner?.name === d.name ? undefined : d.owner?.name}
          onClose={() => setOpen(null)}
          onStep={
            shown.length < 2
              ? undefined
              : (by) => setOpen(shown[(at + by + shown.length) % shown.length]?.name ?? null)
          }
          actions={
            ACCOUNT[d.name] !== undefined ? (
              <Button
                variant="outline"
                onClick={() => {
                  setOpen(null)
                  onAccount(ACCOUNT[d.name] ?? '')
                }}
              >
                Open the account
              </Button>
            ) : d.name.startsWith('Daedalus token') ? (
              <Button asChild variant="outline">
                <Link to="/settings" search={{ tab: 'developer' }}>
                  Open its page
                </Link>
              </Button>
            ) : d.kind === 'vpn' ? (
              <Button asChild variant="outline">
                <Link
                  to="/c/$category"
                  params={{ category: 'network' }}
                  search={{ tab: 'outbound' }}
                >
                  See what uses it
                </Link>
              </Button>
            ) : undefined
          }
        >
          <PanelFacts
            rows={[
              { k: 'Ends', v: <End d={d} /> },
              ...(d.endsAt === null ? [] : [{ k: 'Left', v: <Until at={d.endsAt * 1000} /> }]),
              { k: 'Renewed', v: renewed(d) },
            ]}
          />
          {d.renews !== '' && (
            <PanelPart title="How to renew it">
              <p className="m-0 text-ui">{d.renews}</p>
            </PanelPart>
          )}
          {d.stops !== '' && (
            <PanelPart title="What stops then">
              <p className="m-0 text-ui">{d.stops}</p>
            </PanelPart>
          )}
          {d.note !== null && <p className={cn(NOTE_SHOWN, 'mt-6')}>{d.note}</p>}
        </SidePanel>
      )}
    </Section>
  )
}
