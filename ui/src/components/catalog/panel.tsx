import { XIcon } from 'lucide-react'
import { Dialog } from 'radix-ui'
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
import { fetchSetupSteps } from '../../server/catalog'
import { setModuleEnabledFn } from '../../server/modules'
import { OutIcon } from '../out-icon'
import { ServiceSettingsButton } from '../service-settings'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Dot, type DotState, FACT } from '../viz'
import { EntryFace } from './tile'
import { lineOf, nameOf, needWords } from './words'

// One thing of the catalog, beside the page: what it needs, what is left to the reader, what adding
// or removing it changes, and the button that does it at the next Apply.

const PANEL =
  'fixed inset-y-2.5 right-2.5 z-[71] flex w-[440px] max-w-[calc(100vw-20px)] flex-col overflow-hidden rounded-2xl bg-popover text-foreground shadow-float outline-none max-rail:inset-x-0 max-rail:top-auto max-rail:bottom-0 max-rail:max-h-[88dvh] max-rail:w-full max-rail:max-w-none max-rail:rounded-b-none'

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
    <Dialog.Root open={shelf !== null} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        {/* Beside the page, which stays readable; over it on a phone. */}
        <Dialog.Overlay className="fixed inset-0 z-[70] max-rail:bg-[color-mix(in_oklch,var(--overlay)_45%,transparent)]" />
        <Dialog.Content className={PANEL} aria-describedby={undefined}>
          {shelf !== null && (
            <Entry key={shelf.id} shelf={shelf} catalog={catalog} switches={switches} />
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

function Entry({
  shelf,
  catalog,
  switches,
}: {
  shelf: Shelf
  catalog: Catalog
  switches: ModuleSwitch[]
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

  const turn = () =>
    run(async () => {
      if (!pkg) return setModuleEnabledFn({ data: { id, enabled: next } })
      const d = packageDiff(id, catalog, switches, next)
      for (const [m, on] of Object.entries(d?.changes ?? {})) {
        const answer = await setModuleEnabledFn({ data: { id: m, enabled: on } })
        if (!answer.ok) return answer
      }
      return { ok: true as const }
    })

  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto p-5">
        <header className="mb-7 flex items-start gap-3.5">
          <EntryFace s={shelf} size={40} />
          <div className="min-w-0 flex-1">
            <Dialog.Title className="m-0 text-section">{nameOf(shelf)}</Dialog.Title>
            <p className="m-0 text-muted-foreground text-ui">
              {pending
                ? desired
                  ? 'Added when you apply'
                  : 'Removed when you apply'
                : running
                  ? structural
                    ? 'Always here'
                    : 'Here already'
                  : lineOf(shelf) || 'Not here yet'}
            </p>
          </div>
          {!pkg && <ServiceSettingsButton ids={[id]} size="xs" />}
          <Dialog.Close asChild>
            <Button type="button" variant="ghost" size="icon-sm" aria-label="Close">
              <XIcon className="size-4" />
            </Button>
          </Dialog.Close>
        </header>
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
      </div>
      <footer className="flex flex-wrap items-center gap-x-4 gap-y-2 border-border border-t px-5 py-3 max-rail:pb-[calc(12px+env(safe-area-inset-bottom))]">
        {structural ? (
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
              {pending ? 'Leave it as it is' : next ? 'Add it' : 'Remove it'}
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
        )}
      </footer>
    </>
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
