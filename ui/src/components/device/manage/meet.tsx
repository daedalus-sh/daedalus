import { type ReactNode, useCallback, useEffect, useId, useState } from 'react'
import { SITE } from '../../../host/controller/generated/constants'
import { post } from '../../../lib/browser-sign-in'
import { until } from '../../../lib/format'
import {
  type Meeting,
  type MeetingNow,
  meeting,
  type Newcomer,
  readMeeting,
} from '../../../lib/meeting'
import { osName } from '../../../lib/os-name'
import { LEVEL_OPTIONS, type Level } from '../../../lib/phones'
import { FIELD } from '../../access/frame'
import { HAS_SESSION } from '../../in-browser'
import { useNow, usePoll } from '../../poll'
import { ERROR_NOTE, FIELD_LABEL } from '../../settings/shared'
import { Button } from '../../ui/button'
import { Input } from '../../ui/input'
import { Picker } from '../../ui/picker'
import { useAction } from '../../use-action'
import { DevicePhoto } from '../photo'
import { Qr } from './qr'

// A computer or a phone joins by one code this page shows. It is typed or scanned there, each then
// shows the other's name, and both people say yes. The controller holds every rule
// (agent/src/controller/meeting.rs); while its meeting server is off, none of this shows.

export const LINE = 'm-0 max-w-[60ch] text-pretty text-body text-muted-foreground'
const MOVING: readonly string[] = ['open', 'met', 'waiting']

/** What was last heard, so that coming back to the page shows it at once. */
let last: Meeting | null = null

export type Meets = { m: Meeting | null; set: (v: unknown) => void }

export function useMeeting(owner: boolean): Meets {
  const [m, setM] = useState(last)
  const keep = useCallback((next: Meeting | null) => {
    last = next
    setM(next)
  }, [])
  const load = useCallback(
    () =>
      meeting()
        .then(keep)
        .catch(() => undefined),
    [keep],
  )
  const active = HAS_SESSION && owner
  useEffect(() => {
    if (active) void load()
  }, [active, load])
  usePoll(load, MOVING.includes(m?.now?.stage ?? '') ? 2_000 : 20_000, active)
  const set = useCallback((v: unknown) => keep(readMeeting(v)), [keep])
  return { m: active ? m : null, set }
}

export function Meet({ now, set }: { now: MeetingNow | null; set: Meets['set'] }) {
  // How one came out is told to whoever saw it begin, and until they are done with it.
  const [saw, setSaw] = useState<string | null>(null)
  const moving = now !== null && MOVING.includes(now.stage)
  const id = now?.id ?? null
  useEffect(() => {
    if (moving) setSaw(id)
  }, [moving, id])
  const shown = moving || (id !== null && id === saw) ? now : null
  return (
    <Panel>
      {shown === null ? (
        <Plain title="Add a computer or a phone">
          <p className={LINE}>You get a code to type or scan there. It works once.</p>
          <Show set={set}>Show a code</Show>
        </Plain>
      ) : (
        <Stage now={shown} set={set} onDone={() => setSaw(null)} />
      )}
    </Panel>
  )
}

export const Panel = ({ children }: { children: ReactNode }) => (
  <section
    className="mb-11 rounded-2xl bg-raised p-6 max-rail:p-5"
    data-place="computers/manage#Add a computer or a phone"
  >
    {children}
  </section>
)

function Stage({ now, set, onDone }: { now: MeetingNow; set: Meets['set']; onDone: () => void }) {
  const { them } = now
  const name = them?.name ?? 'It'
  if (now.stage === 'open' && now.code !== null)
    return <Code code={now.code} link={now.link} until={now.until} />
  if (now.stage === 'met' && them !== null)
    return <Whose key={now.id} id={now.id} them={them} set={set} />
  if (now.stage === 'waiting')
    return (
      <Plain title={`Now say yes on ${name}`}>
        <p className={LINE}>It asks if this is your home. It joins when you say so there.</p>
      </Plain>
    )
  if (now.stage === 'ended')
    return (
      <Plain title="It did not join">
        {now.why !== null && <p className={LINE}>{sentence(now.why)}</p>}
        <Show set={set}>Show a new code</Show>
      </Plain>
    )
  return (
    <Plain title={now.stage === 'joined' ? `${name} has joined` : `${name} may join`}>
      <p className={LINE}>
        {now.stage === 'expected'
          ? 'Its last answer did not arrive. If you said yes there too, it joins by itself within ten minutes.'
          : them?.phone === true
            ? 'Keep its app open for a moment, while it finishes.'
            : 'It appears below when it connects. It allows nothing until you turn something on.'}
      </p>
      <Button variant="outline" onClick={onDone}>
        Done
      </Button>
    </Plain>
  )
}

const sentence = (s: string) =>
  `${s.charAt(0).toUpperCase()}${s.slice(1)}${/[.?!]$/.test(s) ? '' : '.'}`

export const Plain = ({ title, children }: { title: string; children: ReactNode }) => (
  <div className="flex flex-col items-start gap-4">
    <h2 className="m-0 text-section">{title}</h2>
    {children}
  </div>
)

function Show({ set, children }: { set: Meets['set']; children: string }) {
  const { run, busy, error } = useAction()
  return (
    <>
      <Button
        disabled={busy}
        onClick={() => run(() => post('meeting/show'), { invalidate: false, onDone: set })}
      >
        {busy ? 'Making a code' : children}
      </Button>
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
    </>
  )
}

export function Code({
  code,
  link,
  until: end,
  onOver,
  children,
}: {
  code: string
  link: string | null
  /** Unix seconds. */
  until: number
  onOver?: () => void
  children?: ReactNode
}) {
  const clock = useNow(true)
  const over = clock !== null && end <= clock / 1000
  useEffect(() => {
    if (over) onOver?.()
  }, [over, onOver])
  return (
    <div className="flex flex-wrap items-start gap-x-8 gap-y-5">
      {link !== null && <Qr text={link} />}
      <div className="flex min-w-0 flex-1 basis-64 flex-col items-start gap-4">
        <h2 className="m-0 text-section">Type this on the computer, or scan it with the phone</h2>
        <p className="m-0 select-all font-mono text-[1.75rem] text-foreground leading-tight tracking-[0.08em]">
          {code}
        </p>
        <p className={LINE}>
          Daedalus has to be there first, from{' '}
          <a href={`https://${SITE}`} target="_blank" rel="noreferrer" className="text-foreground">
            {SITE}
          </a>
          . Open it and enter the code. With no screen there, run{' '}
          <code className="font-mono text-ui">sudo daedalus-agent join {code}</code>.
        </p>
        {children}
        <p className="m-0 text-ui text-muted-foreground tabular-nums">
          Works once. Ends in {clock === null ? 'ten minutes' : until(end - clock / 1000)}
        </p>
      </div>
    </div>
  )
}

function Whose({ id, them, set }: { id: string; them: Newcomer; set: Meets['set'] }) {
  const ids = { level: useId(), password: useId() }
  const [password, setPassword] = useState('')
  const [level, setLevel] = useState<Level>('look')
  const { run, busy, error, what } = useAction()
  const answer = (path: string, more: Record<string, string>) =>
    run(() => post(path, { id, key: them.key, ...more }), {
      what: path,
      invalidate: false,
      onDone: set,
    })
  return (
    <div className="flex flex-wrap items-start gap-6">
      <DevicePhoto os={them.system} name={them.name} className="size-24 max-rail:size-16" />
      <form
        className="flex min-w-56 flex-1 flex-col items-start gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          answer('meeting/mine', them.phone ? { password, level } : { password })
        }}
      >
        <div>
          <h2 className="m-0 text-section">Whose is {them.name}?</h2>
          <p className="m-0 text-ui text-muted-foreground">
            {osName(them.system)}. Your code was used there.
          </p>
        </div>
        <p className={LINE}>In this version every computer belongs to you.</p>
        <div className="flex flex-wrap gap-4">
          {them.phone && (
            <div className={FIELD}>
              <label className={FIELD_LABEL} htmlFor={ids.level}>
                What it can do
              </label>
              <Picker
                id={ids.level}
                value={level}
                options={LEVEL_OPTIONS}
                onChange={(v) => setLevel(v as Level)}
                className="h-9 w-48"
              />
            </div>
          )}
          <div className={FIELD}>
            <label className={FIELD_LABEL} htmlFor={ids.password}>
              Your password
            </label>
            <Input
              id={ids.password}
              type="password"
              value={password}
              autoComplete="current-password"
              autoFocus
              className="h-9 w-64"
              onChange={(e) => setPassword(e.target.value)}
            />
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button type="submit" disabled={busy || password === ''}>
            {busy && what === 'meeting/mine' ? 'Adding it' : 'It is mine'}
          </Button>
          <Button
            type="button"
            variant="ghost"
            disabled={busy}
            onClick={() => answer('meeting/refuse', {})}
          >
            {busy && what === 'meeting/refuse' ? 'Turning it away' : 'I do not know it'}
          </Button>
        </div>
        {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      </form>
    </div>
  )
}
