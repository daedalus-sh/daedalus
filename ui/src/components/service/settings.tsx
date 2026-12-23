import { type ReactNode, useEffect, useId, useState } from 'react'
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

/** One setting: its name and what it does at the left, its control beside it. */
export function Setting({
  name,
  help,
  children,
}: {
  name: ReactNode
  help?: ReactNode
  children: ReactNode
}) {
  return (
    <div className="grid grid-cols-[200px_minmax(0,1fr)] gap-x-10 gap-y-2.5 border-border border-t py-6 first:border-t-0 first:pt-0 max-rail:grid-cols-1">
      <h2 className="m-0 font-semibold text-body">{name}</h2>
      <div className="min-w-0">
        {children}
        {help !== undefined && (
          <p className="mt-2.5 mb-0 max-w-[36rem] text-muted-foreground text-ui">{help}</p>
        )}
      </div>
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
    <>
      <OnOff m={m} name={name} alone={alone} onMoved={onMoved} />
      {web.map((w) => (
        <Web key={w.name} id={m.id} w={w} only={web.length === 1} onMoved={onMoved} />
      ))}
      <Setting name="Made of">
        <p className="m-0 text-muted-foreground [overflow-wrap:anywhere]">
          Module <span className={MONO}>{m.id}</span>
          {m.containers.length > 0 && (
            <>
              , with <span className={MONO}>{m.containers.join(', ')}</span>
            </>
          )}
        </p>
      </Setting>
    </>
  )
}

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
  const [asking, setAsking] = useState(false)
  const { run, busy, error } = useAction()
  const [on, show] = useShown(m.desired, busy, error !== null)
  const move = (enabled: boolean) => {
    setAsking(false)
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
      <span className="flex items-center gap-3">
        <Switch
          aria-label={`${name} on`}
          checked={on}
          disabled={busy || m.structural}
          onCheckedChange={(v) => (v ? move(true) : setAsking(true))}
        />
        {on ? 'On' : 'Off'}
      </span>
      {asking && (
        <div className="mt-4 rounded-2xl bg-raised p-4.5">
          <p className="m-0">
            {m.hostnames.length > 0
              ? `${m.hostnames.join(', ')} will stop answering. `
              : 'It will stop. '}
            Its data stays, and you can switch it on again.
          </p>
          <div className="mt-3.5 flex gap-2">
            <Button type="button" onClick={() => move(false)}>
              Switch off
            </Button>
            <Button type="button" variant="outline" onClick={() => setAsking(false)}>
              Keep it on
            </Button>
          </div>
        </div>
      )}
      <Refused says={error} />
    </Setting>
  )
}

const OPEN = [
  { value: 'home', label: 'At home only' },
  { value: 'all', label: 'From anywhere' },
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
  const write = (patch: { label?: string | null; public?: boolean | null }) =>
    run(async () => {
      const r = await setModuleWebFn({ data: { id, name: w.name, ...patch } })
      onMoved()
      return r
    })
  const save = () => {
    if (typed !== after && wrong === null) write({ label: typed === '' ? null : typed })
  }
  const of = only ? '' : ` of ${w.name}`
  const moved = w.desired.label !== null || w.desired.public !== null
  return (
    <>
      <Setting
        name={<label htmlFor={input}>{`Address${of}`}</label>}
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
            disabled={busy}
            spellCheck={false}
            autoCapitalize="off"
            onChange={(e) => setText(e.target.value)}
            onBlur={save}
            onKeyDown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur()
            }}
          />
          <span className="min-w-0 truncate text-muted-foreground">.{site.baseDomain}</span>
        </span>
        <Refused says={wrong} />
      </Setting>
      <Setting
        name={`Who can open it${of}`}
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
            write({ public: v === 'all' })
          }}
        />
        {moved && (
          <Button
            type="button"
            variant="link"
            className="mt-3 block font-normal"
            disabled={busy}
            onClick={() => write({ label: null, public: null })}
          >
            Back to how it came
          </Button>
        )}
        <Refused says={error} />
      </Setting>
    </>
  )
}

function Refused({ says }: { says: string | null }) {
  return says === null ? null : (
    <p className="mt-2.5 mb-0 text-danger-ink text-ui" role="alert">
      {says}
    </p>
  )
}
