import { FilePenLine } from 'lucide-react'
import { useEffect, useState } from 'react'
import { called } from '../../lib/called'
import { cn } from '../../lib/cn'
import type { UpdateNotes } from '../../lib/dashboard/update-rows'
import { DASH } from '../../lib/format'
import { pageLogs } from '../../lib/modules/page-logs'
import type { ModulePage } from '../../lib/operation-types'
import { errorText } from '../../lib/redact'
import { fetchProbeHealth } from '../../server/modules'
import { fetchUpdateNotes } from '../../server/updates'
import { TWO } from '../figure'
import { Face, Row } from '../home/rows'
import { type Notes, NotesPanel } from '../image-row-parts'
import { LogBoard } from '../logs'
import { PageState, PartRows } from '../parts'
import { compareOf, Open, ServiceHead, verdictOf } from '../service-head'
import { ServiceSettingsButton } from '../service-settings'
import { Dot, Facts, Section } from '../viz'
import { NamedActionControl } from './named-action'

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
  const logs = pageLogs(s)

  if (!page.enabled) {
    return (
      <>
        <PageState>
          <span className="inline-flex items-center gap-2">
            <Dot state="off" />
            Turned off
          </span>
        </PageState>
        <p className="m-0 text-muted-foreground">
          {`${s.name} is turned off. Nothing of it runs or answers; what it kept is still here.`}
        </p>
        <div className="mt-4">
          <ServiceSettingsButton ids={[page.module]} label="Turn it on in its settings" />
        </div>
      </>
    )
  }

  const states = s.services.map((x) => health?.[x.name] ?? null)
  const down = states.filter((x) => x === false).length
  const settings = Object.entries(s.settings)
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot
            state={
              down > 0 ? 'bad' : states.length > 0 && states.every((x) => x === true) ? 'ok' : 'off'
            }
          />
          {states.length === 0
            ? 'Turned on'
            : down > 0
              ? 'It does not answer'
              : states.every((x) => x === true)
                ? 'Answers'
                : 'Not asked yet'}
        </span>
      </PageState>
      <ServiceHead
        logo={logo}
        name={s.name}
        version={gap?.installed ?? null}
        versionNote={s.runs[0] === undefined ? 'It runs no container' : `the image of ${s.runs[0]}`}
        {...(gap === null
          ? {}
          : { verdict: verdictOf(gap), compare: compareOf(gap, `the image of ${s.runs[0]}`) })}
        lede={s.runs.length > 1 ? `Runs ${s.runs.join(', ')}` : 'The service itself'}
        actions={
          <>
            {s.services[0] !== undefined && <Open name={s.name} host={s.services[0].host} />}
            <ServiceSettingsButton ids={[page.module]} />
          </>
        }
      />

      <div className="flex flex-col gap-11">
        {page.actions.length > 0 && (
          <Section title="What you can do">
            <div className="flex flex-col items-start gap-3">
              {page.actions.map((a) => (
                <NamedActionControl
                  key={a.name}
                  module={page.module}
                  action={a.name}
                  label={a.label}
                />
              ))}
            </div>
          </Section>
        )}
        <div className={TWO}>
          {s.services.length > 0 && (
            <Section title="How it is reached">
              <div>
                <Facts
                  list
                  rows={s.services.map((svc) => ({
                    k: svc.host,
                    v: <Probe state={health?.[svc.name]} />,
                  }))}
                />
                <p className="explain">
                  Each address is asked every minute. It answers when one of the last three minutes
                  did.
                </p>
              </div>
            </Section>
          )}
          <Section title="How it is set">
            {settings.length === 0 ? (
              <p className="m-0 text-muted-foreground text-ui">
                It has nothing to set but its switch and its address.
              </p>
            ) : (
              <Facts list rows={settings.map(([, v]) => ({ k: v.label, v: shown(v.value) }))} />
            )}
          </Section>
        </div>
        {s.setup.length > 0 && (
          <Section title="To set it up">
            <ol
              className={cn(
                'm-0 flex flex-col gap-2 text-ui',
                s.setup.length === 1 ? 'list-none p-0' : 'pl-5',
              )}
            >
              {s.setup.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
          </Section>
        )}
      </div>

      {s.runs.map((run) => {
        const n = notes[run] ?? null
        const data = n?.data ?? null
        if (data !== null && hasSource(data)) return <NotesPanel key={run} notes={n} hasNotes />
        return (
          <PartRows key={run} of="changed">
            <Row
              face={<Face icon={FilePenLine} />}
              name={s.runs.length > 1 ? `What changed, ${called(run)}` : 'What changed'}
              what={
                n?.error != null
                  ? `Could not be read: ${n.error}`
                  : n === null || n.loading
                    ? 'Reading'
                    : 'Nobody publishes it'
              }
            />
          </PartRows>
        )
      })}
      {logs[0] !== undefined && (
        <LogBoard source={logs[0].source} title="What it wrote" neighbours={logs.slice(1)} />
      )}
    </>
  )
}

function hasSource(d: UpdateNotes): boolean {
  return d.repo !== null || d.build !== null
}

/** A setting's value as plain text: never markup, never a secret (the host sends none). */
function shown(v: unknown): string {
  if (v === null || v === undefined) return DASH
  if (typeof v === 'boolean') return v ? 'Yes' : 'No'
  if (Array.isArray(v)) return v.length === 0 ? 'None' : v.map(String).join(', ')
  return typeof v === 'object' ? JSON.stringify(v) : String(v)
}

function Probe({ state }: { state: boolean | null | undefined }) {
  return (
    <span className="inline-flex items-center gap-2">
      <Dot state={state === true ? 'ok' : state === false ? 'bad' : 'off'} />
      {state === true ? 'Answers' : state === false ? 'Does not answer' : 'Not asked yet'}
    </span>
  )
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
