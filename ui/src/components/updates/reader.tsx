import { ArrowRight, ChevronLeft } from 'lucide-react'
import { type ReactNode, useEffect, useState } from 'react'
import { ENGINE_REPO } from '../../lib/engine'
import { ceremonyArmed, ceremonyFor } from '../../lib/image-ceremony'
import { errorText } from '../../lib/redact'
import { breaksOf, dateOf, type Pin, plain, readGap } from '../../lib/updates'
import { fetchUpdateNotes } from '../../server/updates'
import { TypedConfirm } from '../armed-confirm'
import { IconTile } from '../icon-tile'
import { MONO, MONO_FACE } from '../tokens'
import { Button } from '../ui/button'
import { Picker } from '../ui/picker'
import { Dot } from '../viz'
import { Written } from './notes'

// One version to move: what it is, what is new, what to read first, and the button.

type Notes = Awaited<ReturnType<typeof fetchUpdateNotes>>
/** Read once while the page is open: going back to one does not ask again. */
const read = new Map<string, Notes>()

function useNotes(p: Pin): { notes: Notes | null; error: string | null; again: () => void } {
  const id = p.row.container
  const [got, set] = useState<{ id: string; notes: Notes | null; error: string | null } | null>(
    null,
  )
  const [n, setN] = useState(0)
  // biome-ignore lint/correctness/useExhaustiveDependencies: `n` asks again.
  useEffect(() => {
    if (!p.row.hasNotes || read.has(id)) return
    let on = true
    fetchUpdateNotes({ data: { container: id } })
      .then((notes) => {
        read.set(id, notes)
        if (on) set({ id, notes, error: null })
      })
      .catch((e: unknown) => {
        if (on) set({ id, notes: null, error: errorText(e) })
      })
    return () => {
      on = false
    }
  }, [id, n, p.row.hasNotes])
  return {
    notes: read.get(id) ?? null,
    error: got?.id === id ? got.error : null,
    again: () => {
      set(null)
      setN((x) => x + 1)
    },
  }
}

export function ReaderHead({
  icon,
  name,
  versions,
  actions,
  onBack,
}: {
  icon: ReactNode
  name: string
  versions: ReactNode
  actions?: ReactNode
  onBack?: () => void
}) {
  return (
    <>
      {onBack !== undefined && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="-ml-3 hidden self-start @max-[52rem]/page:inline-flex"
          onClick={onBack}
        >
          <ChevronLeft />
          All updates
        </Button>
      )}
      <header className="flex flex-wrap items-center gap-x-4 gap-y-3">
        {icon}
        <div className="min-w-0 flex-1">
          <h2 className="m-0 text-section [overflow-wrap:anywhere]">{name}</h2>
          <div className="flex min-h-7 flex-wrap items-center gap-x-2 text-body text-muted-foreground tabular-nums">
            {versions}
          </div>
        </div>
        {actions !== undefined && (
          <div className="flex flex-none items-center gap-2 max-rail:w-full max-rail:[&>*]:flex-1">
            {actions}
          </div>
        )}
      </header>
    </>
  )
}

/** Why a newer one is not one press away. */
function heldSays(p: Pin): string {
  const r = p.row
  if (r.kind === 'container')
    return 'This one is moved by hand: the new version needs more than a new number.'
  if (r.pinnedIn.repo === 'engine')
    return 'Daedalus brings this one itself. It moves with a new version of Daedalus.'
  return 'This one is moved by hand, in the file that names it.'
}

export function PinReader({
  p,
  chosen,
  onChoose,
  busy,
  refusal,
  quiet,
  onUpdate,
  onBack,
}: {
  p: Pin
  /** The tag it would move to, when it is not the newest. */
  chosen: string | null
  onChoose: (tag: string) => void
  busy: boolean
  refusal: string | null
  /** Several are chosen in the list, so that is the main button now. */
  quiet: boolean
  onUpdate: (toTag: string | null, typed: string) => void
  onBack: () => void
}) {
  const r = p.row
  const { notes, error, again } = useNotes(p)
  const [asks, setAsks] = useState(false)
  const [typed, setTyped] = useState('')
  const tag = r.tag ?? ''
  const to = chosen ?? r.target
  const same = to === null || to === tag
  const ceremony = ceremonyFor({ ...r, tag }, to)
  const ahead = notes?.gap == null ? [] : readGap(notes.gap, same ? null : to).ahead
  const first = breaksOf(ahead).length > 0
  const press = () => {
    if (ceremony !== null || first) setAsks(true)
    else onUpdate(same ? null : to, '')
  }
  const out = ahead[0]
  const said = [
    out === undefined ? null : `Out ${dateOf(out.date)}`,
    r.lockstep.length > 0 ? `Moves together with ${r.lockstep.join(' and ')}` : null,
    p.of === null ? null : `Part of ${p.of}`,
  ].filter((x) => x !== null)

  return (
    <article className="flex min-w-0 flex-col gap-5" aria-label={p.name}>
      <ReaderHead
        onBack={onBack}
        icon={
          p.icon === null ? null : <IconTile src={p.icon} size={52} className="max-rail:size-10!" />
        }
        name={p.name}
        versions={
          <>
            {p.from}
            {p.behind && (
              <>
                <ArrowRight aria-label="to" className="size-4" />
                {!p.held && r.candidates.length > 1 && !(same && chosen === null) ? (
                  <Picker
                    aria-label="Version"
                    look="words"
                    className="-ml-2 font-semibold text-foreground"
                    value={to ?? ''}
                    onChange={onChoose}
                    options={r.candidates.map((c) => ({
                      value: c,
                      label: `${plain(c)}${c === tag ? ', as it is now' : ''}`,
                    }))}
                  />
                ) : (
                  <span className="font-semibold text-foreground">{p.to}</span>
                )}
              </>
            )}
          </>
        }
        actions={
          p.behind && !p.held && !asks ? (
            <Button
              type="button"
              variant={quiet ? 'outline' : 'default'}
              disabled={busy}
              onClick={press}
            >
              {busy ? 'Another update runs' : 'Update'}
            </Button>
          ) : undefined
        }
      />
      {said.length > 0 && (
        <p className="-mt-1 m-0 text-muted-foreground text-ui">{`${said.join('. ')}.`}</p>
      )}
      {p.held && p.behind && (
        <section className="rounded-[14px] bg-raised px-[18px] py-4 text-body">
          <h3 className="m-0 flex items-center gap-2.5 font-bold text-body">
            <Dot state="warn" />
            Held on purpose
          </h3>
          <p className="m-0 mt-1 pl-[17px]">{heldSays(p)}</p>
        </section>
      )}
      {asks && (
        <section
          aria-label="Before it starts"
          className="flex flex-col gap-3 rounded-[14px] bg-raised px-[18px] py-4 text-body"
        >
          <p className="m-0 [overflow-wrap:anywhere]">
            <b className="font-semibold">{`Update ${p.name} to ${same ? p.to : plain(to)}? `}</b>
            {ceremony === null
              ? 'Its notes name things that can break. They are below.'
              : `${ceremony.charAt(0).toUpperCase()}${ceremony.slice(1)}.`}
          </p>
          {ceremony !== null && (
            <TypedConfirm name={r.container} value={typed} onChange={setTyped} />
          )}
          <div className="flex gap-2">
            <Button
              type="button"
              disabled={busy || !ceremonyArmed(r.container, ceremony, typed)}
              onClick={() => onUpdate(same ? null : to, typed)}
            >
              Update
            </Button>
            <Button type="button" variant="outline" onClick={() => setAsks(false)}>
              Not now
            </Button>
          </div>
        </section>
      )}
      {refusal !== null && (
        <p role="alert" className="m-0 text-body text-danger-ink">
          {refusal}
        </p>
      )}

      <PinNotes p={p} of={{ notes, error, again }} to={same ? null : to} />
      <Exact p={p} />
    </article>
  )
}

/** The notes of the versions between the one that runs and `to`. */
function PinNotes({
  p,
  of: { notes, error, again },
  to,
}: {
  p: Pin
  of: ReturnType<typeof useNotes>
  to: string | null
}) {
  return (
    <>
      {!p.row.hasNotes ? (
        <p className="m-0 text-body text-muted-foreground">
          Nobody publishes notes for this one that can be read here.
        </p>
      ) : error !== null ? (
        <p className="m-0 flex flex-wrap items-center gap-3 text-body text-muted-foreground">
          {`Its notes could not be read. ${error}`}
          <Button type="button" variant="outline" size="sm" onClick={again}>
            Try again
          </Button>
        </p>
      ) : notes === null ? (
        <div aria-hidden="true" className="flex flex-col gap-3 pt-2">
          {['w-24', 'w-full', 'w-4/5', 'w-11/12'].map((w) => (
            <span key={w} className={`h-3 rounded bg-raised ${w}`} />
          ))}
        </div>
      ) : (
        <Written notes={notes} to={to} />
      )}
    </>
  )
}

/** The notes and the exact version of one, without a button. */
export function PinAbout({ p }: { p: Pin }) {
  return (
    <>
      {p.held && p.behind && <p className="m-0 text-body">{heldSays(p)}</p>}
      <PinNotes p={p} of={useNotes(p)} to={p.row.target} />
      <Exact p={p} />
    </>
  )
}

/** The exact thing that runs, to copy into a shell. */
function Exact({ p }: { p: Pin }) {
  const r = p.row
  const manual = r.kind === 'manual' ? r : null
  const parts = manual === null ? [] : Object.entries(manual.parts)
  return (
    <footer className="flex flex-col gap-1.5 border-border border-t pt-4 text-muted-foreground text-ui">
      {manual?.note != null && <p className="m-0">{manual.note}</p>}
      {parts.length > 0 && (
        <p className="m-0">{`With ${parts.map(([n, v]) => `${n} ${v}`).join(', ')}.`}</p>
      )}
      {manual !== null && (
        <p className="m-0">
          Written in{' '}
          {manual.pinnedIn.repo === 'engine' ? (
            <a
              className={MONO}
              href={`https://github.com/${ENGINE_REPO}/blob/main/${manual.pinnedIn.path}`}
              target="_blank"
              rel="noreferrer"
            >
              {manual.pinnedIn.path}
            </a>
          ) : (
            <span className={MONO}>{manual.pinnedIn.path}</span>
          )}
        </p>
      )}
      {r.image !== null && (
        <p className={`${MONO_FACE} m-0 text-note`}>
          {r.digest === null ? r.image : `${r.image}@${r.digest.slice(0, 19)}…`}
        </p>
      )}
    </footer>
  )
}
