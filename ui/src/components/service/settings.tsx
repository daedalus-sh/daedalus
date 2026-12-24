import { type ReactNode, useEffect, useId, useState } from 'react'
import { cn } from '../../lib/cn'
import { hostnameError } from '../../lib/hostname'
import {
  type ModuleSwitch,
  type ModuleWeb,
  structuralWhy,
  webLabelAfter,
  webPublicAfter,
} from '../../lib/module-switch'
import { useShown } from '../../lib/shown'
import { useSite } from '../../lib/site-context'
import { setModuleEnabledFn, setModuleWebFn } from '../../server/modules'
import { Segmented } from '../controls'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { Switch } from '../ui/switch'
import { useAction } from '../use-action'
import { startHere, useArmed, useOpener } from '../use-armed'

/** One setting: its name and what it does at the left, its control at the right. */
export function Setting({
  name,
  help,
  below,
  children,
}: {
  name: ReactNode
  help?: ReactNode
  /** Under both: a question, or why it could not be. */
  below?: ReactNode
  children: ReactNode
}) {
  return (
    <div className="border-border border-b py-2.5 last:border-b-0">
      <div className="grid min-h-9 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-6 gap-y-2 max-rail:has-[input]:grid-cols-1 max-rail:has-[[role=radiogroup]]:grid-cols-1">
        <div className="min-w-0">
          <h2 className="m-0 font-semibold text-body">{name}</h2>
          {help !== undefined && (
            <p className="m-0 max-w-[34rem] text-balance text-muted-foreground text-ui">{help}</p>
          )}
        </div>
        <div className="min-w-0">{children}</div>
      </div>
      {below}
    </div>
  )
}

/** A service's settings. Each change is saved at once and waits in the bar until it is applied. */
export function ServiceForm({
  m,
  name,
  web,
  alone,
  onMoved,
}: {
  m: ModuleSwitch
  name: string
  web: readonly ModuleWeb[]
  /** Nothing else is in its module: switching it off is about it alone. */
  alone: boolean
  onMoved: () => void
}) {
  return (
    <div className="-mt-2.5">
      <OnOff m={m} name={name} alone={alone} onMoved={onMoved} />
      {web.map((w) => (
        <Web key={w.name} id={m.id} w={w} only={web.length === 1} onMoved={onMoved} />
      ))}
      <Setting
        name="Made of"
        help={
          m.containers.length > 0 && (
            <span className={cn(MONO, 'text-pretty')}>{m.containers.join(', ')}</span>
          )
        }
      >
        <span className={cn(MONO, 'text-muted-foreground')} title="The name it has in the setup">
          {m.id}
        </span>
      </Setting>
    </div>
  )
}

/** Long enough to read what stops. */
const QUESTION_MS = 30_000

function OnOff({
  m,
  name,
  alone,
  onMoved,
}: {
  m: ModuleSwitch
  name: string
  alone: boolean
  onMoved: () => void
}) {
  const [asking, ask, keep] = useArmed(QUESTION_MS)
  const { run, busy, error } = useAction()
  const [on, show] = useShown(m.desired, busy, error !== null)
  const opener = useOpener(asking, !busy)
  const move = (enabled: boolean) => {
    keep()
    show(enabled)
    run(async () => {
      const r = await setModuleEnabledFn({ data: { id: m.id, enabled } })
      onMoved()
      return r
    })
  }
  const waits = m.desired !== m.running
  return (
    <Setting
      name="On"
      below={
        <>
          {asking && (
            <div className="mt-3 mb-1.5 rounded-2xl bg-raised p-4.5">
              <p className="m-0">
                {m.hostnames.length > 0
                  ? `${m.hostnames.join(', ')} will stop answering. `
                  : 'It will stop. '}
                Its data stays, and you can turn it on again.
              </p>
              <div className="mt-3.5 flex gap-2">
                <Button type="button" onClick={() => move(false)}>
                  Turn off
                </Button>
                <Button ref={startHere} type="button" variant="outline" onClick={keep}>
                  Keep it on
                </Button>
              </div>
            </div>
          )}
          <Refused says={error} />
        </>
      }
      help={
        m.structural
          ? `Always on: ${structuralWhy(m)}.`
          : waits
            ? `${m.desired ? 'Starts' : 'Stops'} when you apply.`
            : alone
              ? 'Off stops it and keeps its data.'
              : `Off stops it with everything it comes with: ${m.containers.join(', ')}. The data stays.`
      }
    >
      <Switch
        ref={opener}
        aria-label={`${name} on`}
        checked={on}
        disabled={busy || m.structural}
        onCheckedChange={(v) => (v ? move(true) : ask())}
      />
    </Setting>
  )
}

const OPEN = [
  { value: 'home', label: 'At home only' },
  { value: 'all', label: 'Anyone' },
] as const

function Web({
  id,
  w,
  only,
  onMoved,
}: {
  id: string
  w: ModuleWeb
  only: boolean
  onMoved: () => void
}) {
  const site = useSite()
  const after = webLabelAfter(w)
  const [text, setText] = useState(after)
  const address = useAction()
  const { run, busy, error } = useAction()
  const [open, showOpen] = useShown<'home' | 'all'>(
    webPublicAfter(w) ? 'all' : 'home',
    busy,
    error !== null,
  )
  const input = useId()
  // The box follows what is saved, not its own edits.
  useEffect(() => setText(after), [after])
  const typed = text.trim().toLowerCase()
  const wrong =
    typed === '' || typed === after ? null : hostnameError(site, `${typed}.${site.baseDomain}`, [])
  const write = (by: typeof run, patch: { label?: string | null; public?: boolean | null }) =>
    by(async () => {
      const r = await setModuleWebFn({ data: { id, name: w.name, ...patch } })
      onMoved()
      return r
    })
  const save = () => {
    if (typed === after || wrong !== null || address.busy) return
    // Emptied, it is the name it came with, which it may have already.
    if (typed === '' && w.desired.label === null) return setText(after)
    write(address.run, { label: typed === '' ? null : typed })
  }
  const of = only ? '' : ` of ${w.name}`
  const moved = w.desired.label !== null || w.desired.public !== null
  return (
    <>
      <Setting
        name={<label htmlFor={input}>{`Address${of}`}</label>}
        below={<Refused says={wrong ?? address.error} />}
        help={
          after !== w.label
            ? `Now ${w.hostname}. It moves when you apply.`
            : w.aliases.length > 0
              ? `It answers at ${w.aliases.join(', ')} too.`
              : undefined
        }
      >
        <span className="flex min-w-0 items-center gap-2">
          <Input
            id={input}
            className="w-[13rem] min-w-0"
            value={text}
            readOnly={address.busy}
            aria-invalid={wrong !== null || address.error !== null}
            spellCheck={false}
            autoCapitalize="off"
            onChange={(e) => setText(e.target.value)}
            onBlur={save}
            onKeyDown={(e) => {
              if (e.key === 'Enter') save()
              if (e.key === 'Escape' && typed !== after) {
                e.preventDefault()
                setText(after)
                address.clear()
              }
            }}
          />
          <span className="min-w-0 truncate text-muted-foreground">
            {address.busy ? 'Saving…' : `.${site.baseDomain}`}
          </span>
        </span>
      </Setting>
      <Setting
        name={`Who can open it${of}`}
        below={
          <>
            {moved && (
              <Button
                type="button"
                variant="link"
                className="mt-1 font-normal"
                disabled={busy || address.busy}
                onClick={() => write(run, { label: null, public: null })}
              >
                Back to how it came
              </Button>
            )}
            <Refused says={error} />
          </>
        }
        help={
          open === 'home'
            ? 'Only on your own network, or on a computer connected to it.'
            : 'Anyone who has the address, from anywhere. Its own sign-in decides who gets in.'
        }
      >
        <Segmented
          value={open}
          label={`Who can open ${w.name}`}
          disabled={busy}
          options={[...OPEN]}
          onChange={(v) => {
            showOpen(v)
            write(run, { public: v === 'all' })
          }}
        />
      </Setting>
    </>
  )
}

function Refused({ says }: { says: string | null }) {
  return says === null ? null : (
    <p className="mt-1.5 mb-0 text-danger-ink text-ui" role="alert">
      {says}
    </p>
  )
}
