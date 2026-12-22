import { useState } from 'react'
import { type ModuleSwitch, structuralWhy } from '../../lib/module-switch'
import {
  installPreview,
  packageDiff,
  removePreview,
  type Shelf,
  setupProgress,
  shelves,
  stateOf,
} from '../../lib/modules/catalog'
import type { Catalog, CatalogNeed, SetupStep, SetupSteps } from '../../lib/operation-types'
import { fetchSetupSteps } from '../../server/catalog'
import { setModuleEnabledFn } from '../../server/modules'
import { ServiceSettingsButton } from '../service-settings'
import { Mono, NOTE, NOTE_SHOWN, SECTIONS, Section } from '../settings/shared'
import { CELL_QUIET } from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Chip } from '../viz'
import { InstallTile, needWords, PackageTile, RemoveTile } from './tiles'

// The catalog (wave 6.6.6): every app, connector and package this box can
// run, on or off. Each says what it needs and whether the box has it, the
// setup the operator does by hand (in order: where, the plain values to
// enter, and how it is known done: the vault file it returns, or what to
// check), and before it is installed or removed, what that takes. Install
// and remove are the module switch that already exists, into the draft,
// landed by Apply; removal keeps what the entry stored, and says what. The
// cog on each entry is a service page's (components/service-settings.tsx):
// where its hostnames answer and whether the tunnel carries them, as the old
// Settings › Modules had it (wave 6.6.7).

const ROW = 'flex flex-col gap-2 border-hairline border-b px-5 py-4 last:border-b-0'

function Needs({ needs }: { needs: CatalogNeed[] }) {
  if (needs.length === 0) return null
  return (
    <ul className="m-0 flex list-none flex-col gap-1 p-0 text-[0.8rem]">
      {needs.map((n) => (
        <li key={n.need} className="flex flex-wrap items-baseline gap-x-2">
          <span className="text-muted-foreground">needs</span>
          <Mono className="text-foreground">{needWords(n)}</Mono>
          {n.met === null ? (
            <Chip tone="muted">a machine decides</Chip>
          ) : n.met ? (
            <Chip tone="ok">met</Chip>
          ) : (
            <Chip tone={n.missing === 'block' ? 'warn' : 'info'}>
              {n.missing === 'block' ? 'missing' : 'missing, runs without it'}
            </Chip>
          )}
          <span className="text-muted-foreground">{n.reason}</span>
        </li>
      ))}
    </ul>
  )
}

const STEP_STATE: Record<SetupStep['state'], { tone: 'ok' | 'warn' | 'muted'; words: string }> = {
  provided: { tone: 'ok', words: 'done' },
  missing: { tone: 'warn', words: 'to do' },
  manual: { tone: 'muted', words: 'check by hand' },
}

/** The setup, in order: what to do, where, what to enter, how it is known done. */
export function SetupList({ steps }: { steps: SetupStep[] }) {
  if (steps.length === 0) return <span className={CELL_QUIET}>Nothing to set up by hand.</span>
  return (
    <ol className="m-0 flex list-decimal flex-col gap-3 pl-5 text-[0.8rem]">
      {steps.map((s) => {
        const state = STEP_STATE[s.state]
        return (
          <li key={s.id} className="flex flex-col gap-1">
            <span className="flex flex-wrap items-baseline gap-x-2">
              <span className="text-foreground">{s.text}</span>
              <Chip tone={state.tone}>{state.words}</Chip>
            </span>
            {s.url !== null && (
              <a className="underline" href={s.url} target="_blank" rel="noreferrer noopener">
                {s.url}
              </a>
            )}
            {Object.keys(s.values).length > 0 && (
              <span className="flex flex-wrap gap-x-3 gap-y-1">
                {Object.entries(s.values).map(([k, v]) => (
                  <span key={k}>
                    <span className="text-muted-foreground">{k}</span> <Mono>{v}</Mono>
                  </span>
                ))}
              </span>
            )}
            {s.slot !== null && (
              <span className="text-muted-foreground">
                Returns the vault file <Mono>{s.slot}</Mono> in this module’s folder.
              </span>
            )}
            {s.verify !== null && (
              <span className="text-muted-foreground">Done when: {s.verify}</span>
            )}
          </li>
        )
      })}
    </ol>
  )
}

function EntryRow({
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
  const [asked, setAsked] = useState<boolean | null>(null)
  const [steps, setSteps] = useState<SetupSteps | null>(null)
  const [open, setOpen] = useState(false)
  const { run, busy, error } = useAction()
  const progress = setupProgress(steps?.setup ?? entry.setup)
  const pkg = entry.form === 'package'
  const refused =
    asked === null
      ? false
      : pkg
        ? false
        : asked
          ? installPreview(entry, switches).refused
          : (removePreview(id, catalog)?.refused ?? true)

  const toggleSetup = () => {
    const next = !open
    setOpen(next)
    // The steps as they stand now (a vault file may have landed since).
    if (next)
      run(
        async () => {
          setSteps(await fetchSetupSteps({ data: { module: id } }))
        },
        { invalidate: false },
      )
  }

  const add = () =>
    run(async () => {
      if (asked === null) return
      if (pkg) {
        const d = packageDiff(id, catalog, switches, asked)
        for (const [m, on] of Object.entries(d?.changes ?? {})) {
          const answer = await setModuleEnabledFn({ data: { id: m, enabled: on } })
          if (!answer.ok) return answer
        }
        setAsked(null)
        return { ok: true as const }
      }
      const answer = await setModuleEnabledFn({ data: { id, enabled: asked } })
      if (answer.ok) setAsked(null)
      return answer
    })

  return (
    <li className={ROW}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span className="text-foreground">{entry.name}</span>
        <Mono className="text-muted-foreground">{id}</Mono>
        <Chip tone={running ? 'ok' : 'muted'}>{running ? 'installed' : 'not installed'}</Chip>
        {desired !== running && (
          <Chip tone="warn">{desired ? 'installed after Apply' : 'removed after Apply'}</Chip>
        )}
        {structural && (
          <span title={structuralWhy(switches.find((s) => s.id === id) ?? {})}>
            <Chip tone="info">always on</Chip>
          </span>
        )}
        {progress.total > 0 && (
          <Chip tone={progress.next === null ? 'ok' : 'info'}>
            setup {String(progress.done)}/{String(progress.total)}
          </Chip>
        )}
        <span className="ml-auto flex items-center gap-2">
          {!pkg && <ServiceSettingsButton ids={[id]} size="xs" />}
          <Button size="sm" variant="ghost" onClick={toggleSetup}>
            {open ? 'Hide setup' : 'Setup'}
          </Button>
          {!structural && asked === null && (
            <Button size="sm" variant="outline" onClick={() => setAsked(!desired)}>
              {desired ? 'Remove…' : 'Install…'}
            </Button>
          )}
        </span>
      </div>
      {pkg && entry.parts.length > 0 && (
        <span className="text-[0.8rem] text-muted-foreground">
          Members: {entry.parts.map((m) => catalog.entries[m]?.name ?? m).join(', ')}
        </span>
      )}
      <Needs needs={steps?.needs ?? entry.needs} />
      {open && <SetupList steps={steps?.setup ?? entry.setup} />}
      {asked !== null && (
        <>
          {pkg ? (
            <PackageTile id={id} catalog={catalog} switches={switches} enable={asked} />
          ) : asked ? (
            <InstallTile shelf={shelf} switches={switches} />
          ) : (
            <RemoveTile id={id} catalog={catalog} />
          )}
          {asked && !pkg && entry.setup.length > 0 && <SetupList steps={entry.setup} />}
          <div className="flex gap-2">
            <Button size="sm" disabled={refused || busy} onClick={add}>
              Add to the draft
            </Button>
            <Button size="sm" variant="outline" disabled={busy} onClick={() => setAsked(null)}>
              Cancel
            </Button>
          </div>
        </>
      )}
      {error !== null && <span className="text-[0.8rem] text-danger">{error}</span>}
    </li>
  )
}

function ShelfSection({
  title,
  description,
  items,
  catalog,
  switches,
}: {
  title: string
  description: string
  items: Shelf[]
  catalog: Catalog
  switches: ModuleSwitch[]
}) {
  if (items.length === 0) return null
  return (
    <Section
      title={title}
      description={description}
      aside={String(items.length)}
      body={
        <ul className="m-0 list-none p-0">
          {items.map((s) => (
            <EntryRow key={s.id} shelf={s} catalog={catalog} switches={switches} />
          ))}
        </ul>
      }
    />
  )
}

export function CatalogPage({
  catalog,
  switches,
}: {
  catalog: Catalog | null
  switches: ModuleSwitch[]
}) {
  if (catalog === null)
    return (
      <p className={NOTE_SHOWN}>
        The catalog is read by the controller, which does not serve it yet on this box.
      </p>
    )
  const s = shelves(catalog)
  return (
    <div className={SECTIONS}>
      <ShelfSection
        title="Apps"
        description="What this box can run for you, installed or not."
        items={s.apps}
        catalog={catalog}
        switches={switches}
      />
      <ShelfSection
        title="Connectors"
        description="What lets an assistant reach an app or a service."
        items={s.connectors}
        catalog={catalog}
        switches={switches}
      />
      <ShelfSection
        title="Packages"
        description="Several entries switched together."
        items={s.packages}
        catalog={catalog}
        switches={switches}
      />
      <p className={NOTE}>
        Installing or removing goes to the draft and lands with the next Apply, like any module
        switch. Removing keeps what it stored: its state, databases and vault files stay, and
        installing it again finds them. A setup step is done when its vault file is there; a step
        the box cannot see says how to check it.
      </p>
    </div>
  )
}
