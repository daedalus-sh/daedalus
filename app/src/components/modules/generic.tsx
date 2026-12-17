import { useEffect, useState } from 'react'
import type { UpdateNotes } from '../../lib/dashboard/update-rows'
import { errorText } from '../../lib/redact'
import { fetchProbeHealth, type ModulePage, type ModuleSubject } from '../../server/modules'
import { fetchUpdateNotes } from '../../server/updates'
import { type Notes, NotesPanel } from '../image-row-parts'
import { LogBoard } from '../logs'
import { compareOf, Open, ServiceHead, verdictOf } from '../service-head'
import { ServiceSettingsButton } from '../service-settings'
import { FOOT, MONO, NOTE } from '../tokens'
import { Board, BoardGrid, Chip } from '../viz'
import { NamedActionControl } from './named-action'
import { QuietState } from './parts'

// The generic module page (Daedalus 1.0, wave 6.6.2): reviewed release code
// that draws any module whose manifest selects it, from what that manifest
// and the host's provenance say the module is (nix/lib/manifest/faces.nix).
//
// Its version, changelog and logs are each container's, read through the
// operations the Updates page already uses; its health is each published
// service's probe. Settings are the module's own, changed through the
// switch dialog every module page opens (a draft, then Apply). Named actions
// are the only thing it can start, and only through the preview and the
// binding (named-action.tsx). Nothing in the manifest reaches the page as
// code or markup: names, ids and plain values only.

export type GenericPage = ModulePage

/** A mark the UI ships, by file name; anything else draws the module's initial. */
const SHIPPED_MARK = /^icon-[a-z0-9-]+\.(?:svg|png)$/

export function GenericModulePage({ page }: { page: GenericPage }) {
  const s = page.subject
  const logo = SHIPPED_MARK.test(s.icon) ? `/${s.icon}` : '/apple-icon.png'
  const notes = useNotes(page.enabled ? s.runs : [])
  const health = useHealth(page.enabled ? s.services.map((x) => x.name) : [])
  const main = s.runs[0] === undefined ? undefined : notes[s.runs[0]]
  const gap = main?.data?.gap ?? null

  if (!page.enabled) {
    return (
      <ServiceHead
        logo={logo}
        name={s.name}
        version={null}
        versionNote="switched off"
        lede="Switched off on this box: nothing runs and nothing answers. The data stays where it is."
        actions={<ServiceSettingsButton ids={[page.module]} label="Turn on in settings" />}
      />
    )
  }

  return (
    <>
      <ServiceHead
        logo={logo}
        name={s.name}
        version={gap?.installed ?? null}
        versionNote={s.runs[0] === undefined ? 'runs no container' : `the ${s.runs[0]} image`}
        {...(gap === null
          ? {}
          : { verdict: verdictOf(gap), compare: compareOf(gap, `the ${s.runs[0]} image`) })}
        lede={
          <>
            Drawn from its manifest: what it runs, what it publishes and what it contributes to this
            box, each read where it lives.
          </>
        }
        actions={
          <>
            <HealthState services={s.services} health={health} />
            {s.services[0] !== undefined && <Open name={s.name} host={s.services[0].host} />}
            <ServiceSettingsButton ids={[page.module]} />
          </>
        }
      />

      <BoardGrid>
        {s.runs.map((run) => {
          const n = notes[run] ?? null
          const data = n?.data ?? null
          // Once read, the notes are a Changelog board of their own; until
          // then, and where nothing maps the image to a project, a board says so.
          return data !== null && hasSource(data) ? (
            <NotesPanel key={`notes-${run}`} notes={n} hasNotes />
          ) : (
            <Board key={`notes-${run}`} title={`${run} changelog`} icon="rows" span={12}>
              <NotesPanel notes={n} hasNotes={data === null} />
            </Board>
          )
        })}

        {s.services.length > 0 && (
          <Board title="Health" icon="◉" span={6}>
            <ul className="m-0 flex list-none flex-col gap-2 p-0">
              {s.services.map((svc) => (
                <li key={svc.name} className="flex items-center justify-between gap-3">
                  <span className={MONO}>{svc.host}</span>
                  <Probe state={health?.[svc.name]} />
                </li>
              ))}
            </ul>
            <p className={FOOT}>
              Each published service is probed at its health path every minute; a page is up when
              any probe in the last three minutes answered.
            </p>
          </Board>
        )}

        <Board title="Settings" icon="⚙" span={6}>
          {Object.keys(s.settings).length === 0 ? (
            <p className={NOTE}>No settings of its own beyond its switch and where it answers.</p>
          ) : (
            <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-2">
              {Object.entries(s.settings).map(([key, v]) => (
                <div key={key} className="contents">
                  <dt className="text-muted-foreground">{v.label}</dt>
                  <dd className={`m-0 ${MONO}`}>{shown(v.value)}</dd>
                </div>
              ))}
            </dl>
          )}
          <p className={FOOT}>Changed in settings, then Apply.</p>
        </Board>

        {s.setup.length > 0 && (
          <Board title="Setup" icon="✓" span={6}>
            <ol className="m-0 flex flex-col gap-1.5 pl-5">
              {s.setup.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
          </Board>
        )}

        {page.actions.length > 0 && (
          <Board title="Actions" icon="▣" span={6}>
            <div className="flex flex-col gap-3">
              {page.actions.map((a) => (
                <NamedActionControl
                  key={a.name}
                  module={page.module}
                  action={a.name}
                  label={a.label}
                />
              ))}
            </div>
          </Board>
        )}

        {s.runs[0] !== undefined && (
          <LogBoard
            source={{ container: s.runs[0] }}
            title={`${s.runs[0]} logs`}
            neighbours={s.runs.slice(1).map((run) => ({
              source: { container: run },
              label: run,
              role: 'container',
              note: `The ${run} container's own output.`,
            }))}
          />
        )}
      </BoardGrid>
    </>
  )
}

function hasSource(d: UpdateNotes): boolean {
  return d.repo !== null || d.build !== null
}

/** A setting's value as plain text: never markup, never a secret (the host sends none). */
function shown(v: unknown): string {
  if (v === null || v === undefined) return '—'
  if (Array.isArray(v)) return v.length === 0 ? 'none' : v.map(String).join(', ')
  return typeof v === 'object' ? JSON.stringify(v) : String(v)
}

function HealthState({
  services,
  health,
}: {
  services: ModuleSubject['services']
  health: Record<string, boolean | null> | null
}) {
  if (services.length === 0) return null
  if (health === null) return <span className={NOTE}>health unknown</span>
  const states = services.map((s) => health[s.name] ?? null)
  if (states.every((x) => x === true)) return <QuietState>up</QuietState>
  if (states.some((x) => x === false)) return <Chip tone="warn">down</Chip>
  return <span className={NOTE}>health unknown</span>
}

function Probe({ state }: { state: boolean | null | undefined }) {
  if (state === true) return <QuietState>up</QuietState>
  if (state === false) return <Chip tone="warn">down</Chip>
  return <span className={NOTE}>not seen</span>
}

/** Each container's release notes, read once per page. */
function useNotes(runs: readonly string[]): Record<string, Notes> {
  const [notes, setNotes] = useState<Record<string, Notes>>({})
  const key = runs.join(',')
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` is the list.
  useEffect(() => {
    let live = true
    for (const container of runs) {
      setNotes((n) => ({ ...n, [container]: { loading: true, data: null, error: null } }))
      fetchUpdateNotes({ data: { container } }).then(
        (data) => {
          if (live) setNotes((n) => ({ ...n, [container]: { loading: false, data, error: null } }))
        },
        (e: unknown) => {
          if (live)
            setNotes((n) => ({
              ...n,
              [container]: { loading: false, data: null, error: errorText(e) },
            }))
        },
      )
    }
    return () => {
      live = false
    }
  }, [key])
  return notes
}

/** The probes' last three minutes, read once per page; null until known or when unreadable. */
function useHealth(probes: readonly string[]): Record<string, boolean | null> | null {
  const [health, setHealth] = useState<Record<string, boolean | null> | null>(null)
  const key = probes.join(',')
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` is the list.
  useEffect(() => {
    if (probes.length === 0) return
    let live = true
    fetchProbeHealth({ data: { probes: [...probes] } }).then(
      (h) => {
        if (live) setHealth(h)
      },
      () => {
        if (live) setHealth(null)
      },
    )
    return () => {
      live = false
    }
  }, [key])
  return health
}
