import { Link } from '@tanstack/react-router'
import type { AllowSwitch, StatusDocument } from '../../host/controller/generated'
import { deviceTo } from '../shell/open'
import { Switch } from '../ui/switch'
import { needs, stops } from './checks'
import { Fold, Group, Lines, PLACE, Setting } from './kit'
import type { View } from './view'

// What a computer lets the server have of it. Joining gives nothing: its owner switches each thing on,
// at the computer, and the computer itself refuses the rest. The words are its own agent's.

const TITLE = 'What your home may use here'
const WHERE =
  'Only its owner can switch these, on the computer itself: in its Daedalus app, under Settings.'

/** The switch that stands in the way of `entry`, by its name; null where nothing does. */
export const denied = (s: StatusDocument | null, entry: string): string | null =>
  s?.allow?.switches?.find((x) => x.entry === entry && !x.on)?.label ?? null

/** Why a setting does nothing yet, and where that changes. */
export const deniedWords = (label: string, here: boolean): string =>
  here
    ? `Switch on “${label}” above first.`
    : `Not allowed there. Its owner switches on “${label}” on the computer itself.`

export function Allowed({ v: { d, here } }: { v: View }) {
  const s = d.status
  const switches = s?.allow?.switches ?? []
  if (switches.length === 0 || here?.c.controller === true) return null
  const apps = s?.containers ?? null
  // An app whose folder's disk is away says so itself.
  const waits = (apps?.apps ?? []).flatMap((a) =>
    a.waiting === null ? [] : [`${a.name}: ${a.waiting}`],
  )
  const wrong = apps?.problem ?? (waits.length === 0 ? null : waits.join(' '))
  return (
    <Group
      title={here === null ? 'What your home may use there' : TITLE}
      place={PLACE(TITLE)}
      note={here === null ? WHERE : 'This computer refuses what is off, whoever asks.'}
    >
      {switches.map((x) => {
        const own = x.entry === 'apps' ? apps : null
        const what =
          own?.doing == null
            ? [x.what, ...(own?.apps ?? []).flatMap((a) => a.without)].join(' ')
            : `${own.doing}.`
        const stop = stops(x)
        // What is off is no failure: it says why it cannot be switched on, quietly.
        const failed = (own === null ? null : wrong) ?? (x.on ? stop : null)
        return (
          <Setting
            key={x.entry}
            name={x.label}
            what={
              x.on || stop === null ? (
                what
              ) : (
                <>
                  {what}
                  <span className="mt-1 block text-foreground">{stop}</span>
                </>
              )
            }
            {...(failed === null ? {} : { wrong: failed })}
          >
            {here === null ? (
              <span className="text-body text-muted-foreground">{x.on ? 'On' : 'Off'}</span>
            ) : (
              <Switch
                aria-label={x.label}
                checked={x.on}
                disabled={here.busy || !here.c.mayChange || (!x.on && stop !== null)}
                onCheckedChange={(on) => here.ask({ do: 'allow', entry: x.entry, on })}
              />
            )}
          </Setting>
        )
      })}
      <Needs switches={switches} />
    </Group>
  )
}

/** All that was looked at, with what was found. */
function Needs({ switches }: { switches: AllowSwitch[] }) {
  const looked = needs(switches)
  if (looked.length === 0) return null
  return (
    <Fold title="What they need" className="border-border border-t pt-2">
      {looked.map(({ label, checks }) => (
        <section key={label} className="mt-3">
          <h3 className="m-0 text-ui text-muted-foreground">{label}</h3>
          <Lines
            rows={checks.map((c) => ({
              id: c.id,
              k: c.name,
              v: c.found ?? 'Could not be read',
              sub: `Needs ${c.needs}`,
            }))}
          />
        </section>
      ))}
    </Fold>
  )
}

/** On a computer that has joined and allows nothing: what to do next. */
export function NothingYet({ v: { d, here } }: { v: View }) {
  const switches = d.status?.allow?.switches ?? []
  if (switches.length === 0 || switches.some((x) => x.on) || here?.c.controller === true)
    return null
  return (
    <p className="m-0 max-w-[56ch] text-body text-muted-foreground">
      {here === null ? (
        `Your home may not use it for anything yet. ${WHERE}`
      ) : (
        <>
          Your home may not use this computer for anything yet. Switch on what it may in{' '}
          <Link {...deviceTo(null, 'settings')} className="font-medium">
            Settings
          </Link>
          .
        </>
      )}
    </p>
  )
}
