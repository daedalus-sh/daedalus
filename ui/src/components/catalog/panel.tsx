import { type ReactNode, useEffect, useState } from 'react'
import { type ModuleSwitch, structuralWhy } from '../../lib/module-switch'
import {
  installPreview,
  packageDiff,
  removePreview,
  type Shelf,
  stateOf,
} from '../../lib/modules/catalog'
import type { Catalog, CatalogNeed, SetupStep, SetupSteps } from '../../lib/operation-types'
import { errorText } from '../../lib/redact'
import { fetchSetupSteps } from '../../server/catalog'
import { setModuleEnabledFn } from '../../server/modules'
import { OutIcon } from '../out-icon'
import { SidePanel } from '../parts/panel'
import { ServiceSettingsButton } from '../service-settings'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Dot, type DotState, FACT } from '../viz'
import { EntryFace } from './tile'
import { lineOf, nameOf, needWords } from './words'

// One thing of the catalog, beside the page: what it needs, what is left to the reader, what adding
// or removing it changes, and the button that does it at the next Apply.

export function EntryPanel({
  shelf,
  catalog,
  switches,
  onClose,
}: {
  shelf: Shelf | null
  catalog: Catalog
  switches: ModuleSwitch[]
  onClose: () => void
}) {
  return (
    shelf !== null && (
      <Entry key={shelf.id} shelf={shelf} catalog={catalog} switches={switches} onClose={onClose} />
    )
  )
}

function Entry({
  shelf,
  catalog,
  switches,
  onClose,
}: {
  shelf: Shelf
  catalog: Catalog
  switches: ModuleSwitch[]
  onClose: () => void
}) {
  const { id, entry } = shelf
  const { running, desired, structural } = stateOf(id, entry, switches)
  const [steps, setSteps] = useState<SetupSteps | null>(null)
  const { run, busy, error } = useAction()
  // As they stand now: a file may have landed since the list was read.
  useEffect(() => {
    let live = true
    fetchSetupSteps({ data: { module: id } }).then(
      (s) => live && setSteps(s),
      () => undefined,
    )
    return () => {
      live = false
    }
  }, [id])

  const pkg = entry.form === 'package'
  const pending = running !== desired
  /** What the button makes of it. */
  const next = !desired
  const refused = pkg
    ? false
    : pending
      ? false
      : next
        ? installPreview(entry, switches).refused
        : (removePreview(id, catalog)?.refused ?? true)
  const needs = steps?.needs ?? entry.needs
  const setup = steps?.setup ?? entry.setup

  const [turning, setTurning] = useState('')
  const turn = () => {
    setTurning(pending ? 'Leaving it…' : next ? 'Adding…' : 'Removing…')
    run(async () => {
      if (!pkg) return setModuleEnabledFn({ data: { id, enabled: next } })
      const d = packageDiff(id, catalog, switches, next)
      const all = Object.entries(d?.changes ?? {})
      for (const [i, [m, on]] of all.entries()) {
        const answer = await setModuleEnabledFn({ data: { id: m, enabled: on } }).catch(
          (e: unknown) => ({ ok: false as const, reason: errorText(e) }),
        )
        if (!answer.ok) {
          const first = i === 0 ? '' : `Only ${String(i)} of ${String(all.length)} went through. `
          return { ok: false as const, reason: first + answer.reason }
        }
      }
      return { ok: true as const }
    })
  }

  return (
    <SidePanel
      title={nameOf(shelf)}
      face={<EntryFace s={shelf} size={40} />}
      state={
        pending
          ? desired
            ? 'Added when you apply'
            : 'Removed when you apply'
          : running
            ? structural
              ? 'Always here'
              : 'Here already'
            : lineOf(shelf) || 'Not here yet'
      }
      {...(pkg ? {} : { beside: <ServiceSettingsButton ids={[id]} size="xs" /> })}
      onClose={onClose}
      actions={
        structural ? (
          <p className="m-0 text-muted-foreground text-ui">
            {structuralWhy(switches.find((s) => s.id === id) ?? {})}
          </p>
        ) : (
          <>
            <Button
              variant={next && !pending ? 'default' : 'outline'}
              disabled={refused || busy}
              onClick={turn}
            >
              {busy ? turning : pending ? 'Leave it as it is' : next ? 'Add it' : 'Remove it'}
            </Button>
            <span className="min-w-0 flex-1 text-muted-foreground text-ui">
              {error !== null ? (
                <span role="alert" className="text-danger-ink">
                  {error}
                </span>
              ) : pending ? (
                'Waits for you to apply.'
              ) : (
                'Nothing changes before you apply.'
              )}
            </span>
          </>
        )
      }
    >
      <div className="flex flex-col gap-7">
        {needs.length > 0 && (
          <Part title="What it needs">
            <ul className="m-0 list-none p-0">
              {needs.map((n) => (
                <Need key={n.need} n={n} />
              ))}
            </ul>
          </Part>
        )}
        {setup.length > 0 && (
          <Part title="Your part">
            <Setup steps={setup} />
          </Part>
        )}
        {pkg ? (
          <Together id={id} catalog={catalog} switches={switches} enable={next} />
        ) : (
          <Changes shelf={shelf} catalog={catalog} switches={switches} adding={!running} />
        )}
      </div>
    </SidePanel>
  )
}

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section>
      <h3 className="m-0 mb-1.5 font-semibold text-body">{title}</h3>
      {children}
    </section>
  )
}

const MET: Record<string, readonly [DotState, string]> = {
  yes: ['ok', 'There'],
  no: ['bad', 'Missing'],
  less: ['warn', 'Missing, works without it'],
  unknown: ['off', 'Cannot be seen from here'],
}

function Need({ n }: { n: CatalogNeed }) {
  const [dot, word] = MET[
    n.met === null ? 'unknown' : n.met ? 'yes' : n.missing === 'block' ? 'no' : 'less'
  ] as readonly [DotState, string]
  return (
    <li className="flex items-start gap-3 border-border border-b py-2 last:border-b-0">
      <span className="mt-2 flex">
        <Dot state={dot} />
      </span>
      <span className="min-w-0 flex-1">
        <span className="block">{needWords(n)}</span>
        <span className="block text-muted-foreground text-ui">{n.reason}</span>
      </span>
      <span className="flex-none text-muted-foreground text-ui">{word}</span>
    </li>
  )
}

const DONE: Record<SetupStep['state'], readonly [DotState, string]> = {
  provided: ['ok', 'Done'],
  missing: ['warn', 'To do'],
  manual: ['off', 'You check it'],
}

/** In order: what to do, where, what to enter, and how it is known done. */
function Setup({ steps }: { steps: readonly SetupStep[] }) {
  return (
    <ol className="m-0 list-none p-0">
      {steps.map((s, i) => {
        const [dot, word] = DONE[s.state]
        return (
          <li
            key={s.id}
            className="flex items-baseline gap-3 border-border border-b py-2.5 last:border-b-0"
          >
            <span className="mt-2 flex self-start">
              <Dot state={dot} />
            </span>
            <div className="grid min-w-0 flex-1 gap-1">
              <span>
                {String(i + 1)}. {s.text}
              </span>
              {s.url !== null && (
                <a
                  className="text-ui [overflow-wrap:anywhere]"
                  href={s.url}
                  target="_blank"
                  rel="noreferrer noopener"
                >
                  {s.url} <OutIcon />
                </a>
              )}
              {Object.entries(s.values).map(([k, v]) => (
                <span key={k} className="text-ui [overflow-wrap:anywhere]">
                  <span className="text-muted-foreground">{k}</span>{' '}
                  <code className={MONO}>{v}</code>
                </span>
              ))}
              {s.slot !== null && (
                <span className="text-muted-foreground text-ui">
                  Kept as the secret <code className={MONO}>{s.slot}</code>
                </span>
              )}
              {s.verify !== null && (
                <span className="text-muted-foreground text-ui">Done when {s.verify}</span>
              )}
            </div>
            <span className="flex-none text-muted-foreground text-ui">{word}</span>
          </li>
        )
      })}
    </ol>
  )
}

function Line({ k, children }: { k: string; children: ReactNode }) {
  return (
    <div className={FACT}>
      <dt className="text-muted-foreground">{k}</dt>
      <dd className="m-0 min-w-0 text-right [overflow-wrap:anywhere]">{children}</dd>
    </div>
  )
}

const Names = ({ of }: { of: readonly string[] }) =>
  of.map((x) => (
    <code key={x} className={`block ${MONO}`}>
      {x}
    </code>
  ))

function Changes({
  shelf: { id, entry },
  catalog,
  switches,
  adding,
}: {
  shelf: Shelf
  catalog: Catalog
  switches: ModuleSwitch[]
  adding: boolean
}) {
  const add = installPreview(entry, switches)
  const away = removePreview(id, catalog)
  const kept = entry.retained
  const works = [...entry.impact.runs, ...entry.impact.units]
  const web = switches.find((s) => s.id === id)?.hostnames ?? []
  return (
    <Part title={adding ? 'What it will change' : 'What it is here'}>
      <dl className="m-0 text-ui">
        {web.length > 0 && <Line k="Its address">{web.join(', ')}</Line>}
        <Line k={adding ? 'Starts' : 'Removing it stops'}>
          {works.length === 0 ? 'Nothing' : <Names of={works} />}
        </Line>
        {kept.state.length > 0 && (
          <Line k={adding ? 'Keeps its files in' : 'Its files stay'}>
            <Names of={kept.state} />
          </Line>
        )}
        {kept.databases.length > 0 && (
          <Line k={adding ? 'Database' : 'Its database stays'}>
            <Names of={kept.databases} />
          </Line>
        )}
        {kept.slots.length > 0 && (
          <Line k={adding ? 'Secrets' : 'Its secrets stay'}>
            <Names of={kept.slots} />
          </Line>
        )}
        <Line k="Known as">
          <code className={MONO}>{id}</code>
        </Line>
      </dl>
      {adding
        ? add.unmet.length > 0 && (
            <Refused>
              Cannot run without {add.unmet.map(needWords).join(', ')}. Add that first.
            </Refused>
          )
        : away !== null && (
            <>
              {away.blocking.length > 0 && (
                <Refused>
                  {away.blocking.map((d) => d.name).join(', ')} cannot run without it. Remove those
                  first.
                </Refused>
              )}
              {away.degrading.map((d) => (
                <p key={d.id} className="mt-2.5 mb-0 text-muted-foreground text-ui">
                  {d.name} goes on without it: {d.need.reason}
                </p>
              ))}
            </>
          )}
    </Part>
  )
}

const Refused = ({ children }: { children: ReactNode }) => (
  <p className="mt-2.5 mb-0 text-danger-ink text-ui">{children}</p>
)

/** Several switched together. */
function Together({
  id,
  catalog,
  switches,
  enable,
}: {
  id: string
  catalog: Catalog
  switches: ModuleSwitch[]
  enable: boolean
}) {
  const d = packageDiff(id, catalog, switches, enable)
  if (d === null) return null
  const name = (m: string) => catalog.entries[m]?.name ?? m
  return (
    <Part title={enable ? 'What it will change' : 'Removing it'}>
      <dl className="m-0 text-ui">
        {(catalog.entries[id]?.parts ?? []).map((m) => (
          <Line key={m} k={name(m)}>
            {d.changes[m] !== undefined
              ? d.changes[m]
                ? 'Is added'
                : 'Is removed'
              : d.retained[m] !== undefined
                ? `Stays, for ${d.retained[m].map(name).join(', ')}`
                : d.explicit.includes(m)
                  ? 'Stays as you chose'
                  : 'Stays as it is'}
          </Line>
        ))}
      </dl>
    </Part>
  )
}
