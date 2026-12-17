import { useEffect, useState } from 'react'
import { usePoll } from '../poll'
import { Chip } from '../viz'
import { ERROR_NOTE, Mono, NOTE, Section } from './shared'

// Who serves each operation while Phase 6 moves them from the app to Rust:
// the controller's own reading of site/dispatch.json (GET /api/dispatch,
// agent/src/service/web/dispatch.rs), which it reloads live. Only the private
// controller UI serves that endpoint; anywhere else it answers 404 and this
// section is not drawn. A UI over the Rust endpoint: nothing is computed here.

type Owner = 'node' | 'both' | 'rust'
type Row = {
  id: string
  effective: Owner
  requested: Owner | null
  pending: boolean
  inactive: boolean
  reason: string
  verdicts?: Record<string, number>
}
type View = {
  version: 1
  requestedError: string | null
  reloadError: string | null
  operations: Row[]
}

const CELL = 'px-3 py-2 text-left align-top'
const HEAD = `${CELL} text-[0.75rem] font-medium text-muted-foreground`
const OWNER_TONE = { node: 'muted', both: 'info', rust: 'accent' } as const

async function read(): Promise<View | null | 'absent'> {
  const res = await fetch('/api/dispatch', {
    mode: 'same-origin',
    credentials: 'same-origin',
    redirect: 'error',
    cache: 'no-store',
  })
  if (res.status === 404) return 'absent'
  if (!res.ok) return null
  const view = (await res.json()) as View
  return view.version === 1 ? view : null
}

// A failed read shows the section as unavailable; the next poll asks again.
const refresh = (set: (view: View | null | 'absent') => void) =>
  read()
    .then(set)
    .catch(() => set(null))

export function Dispatch() {
  const [view, setView] = useState<View | null | 'absent'>(null)
  const load = () => refresh(setView)
  useEffect(() => {
    void refresh(setView)
  }, [])
  usePoll(load, 10_000, view !== 'absent')
  if (view === 'absent') return null
  const pending = view?.operations.filter((r) => r.pending).length ?? 0
  return (
    <Section
      title="Dispatch"
      description={
        <>
          Who serves each operation while it moves from the app to Rust, as{' '}
          <Mono>site/dispatch.json</Mono> asks and as the controller applies it.
        </>
      }
      aside={view === null ? 'unavailable' : `${pending} pending`}
      body={
        view !== null && (
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-[0.8rem]">
              <thead>
                <tr>
                  <th className={HEAD}>Operation</th>
                  <th className={HEAD}>Requested</th>
                  <th className={HEAD}>Effective</th>
                  <th className={HEAD}>Pending</th>
                  <th className={HEAD}>Reason</th>
                </tr>
              </thead>
              <tbody>
                {view.operations.map((r) => (
                  <tr key={r.id} className="border-t border-subtle">
                    <td className={CELL}>
                      <Mono>{r.id}</Mono>
                    </td>
                    <td className={CELL}>{r.requested ?? '—'}</td>
                    <td className={CELL}>
                      {r.inactive ? (
                        <Chip tone="warn">inactive</Chip>
                      ) : (
                        <Chip tone={OWNER_TONE[r.effective]}>{r.effective}</Chip>
                      )}
                    </td>
                    <td className={CELL}>{r.pending ? <Chip tone="warn">pending</Chip> : '—'}</td>
                    <td className={`${CELL} text-muted-foreground`}>
                      {r.reason}
                      {r.verdicts !== undefined && (
                        <span className="mt-1 block font-mono text-[0.75rem]">
                          {Object.entries(r.verdicts)
                            .map(([verdict, n]) => `${verdict} ${n}`)
                            .join(', ')}
                        </span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )
      }
    >
      {view !== null && view.requestedError !== null && (
        <p className={ERROR_NOTE}>{view.requestedError}</p>
      )}
      {view !== null && view.reloadError !== null && (
        <p className={ERROR_NOTE}>Not applied, the table in force stays: {view.reloadError}</p>
      )}
      <p className={NOTE}>
        A change to a browser operation takes effect within seconds of its commit. A tab input, or
        an operation whose handler needs a part an Apply starts, stays pending until the next Apply.
        An input whose module is switched off is kept in the file, inactive.
      </p>
    </Section>
  )
}
