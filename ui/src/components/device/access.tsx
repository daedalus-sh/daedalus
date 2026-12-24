import { useCallback, useEffect, useId, useRef, useState } from 'react'
import { type Person, people, post, session } from '../../lib/browser-sign-in'
import { client } from '../../lib/client'
import { isRecord } from '../../lib/is-record'
import {
  LEVEL_OPTIONS,
  type Level,
  type Phone,
  type Phones as PhoneList,
  phones,
} from '../../lib/phones'
import { escOut, useEsc } from '../esc'
import { HAS_SESSION, InBrowser } from '../in-browser'
import { usePoll } from '../poll'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { Picker } from '../ui/picker'
import { useAction } from '../use-action'
import { Costly } from './costly'
import { Group, Nothing, Setting, Wrong } from './kit'

// What a phone, or Daedalus on a computer, may do here: an owner's to change, with their password
// where it gives more. It comes from its own list (lib/phones.ts), joined to a device by its id.

export type Paired = {
  /** Null until read, and for whoever is not an owner. */
  list: PhoneList | null
  /** Why there is no list. */
  why: 'reading' | 'browser' | 'owner' | (string & {}) | null
  people: Person[]
  load: () => Promise<void>
}

export function usePaired(): Paired {
  const [list, setList] = useState<PhoneList | string>()
  const [everyone, setEveryone] = useState<Person[]>([])
  const [owner, setOwner] = useState<boolean>()

  const load = useCallback(
    () =>
      phones()
        .then((v) => setList('ok' in v ? v.reason : v))
        .catch(() => setList('The server did not answer.')),
    [],
  )
  // The door answers an owner alone, so ask who is here first.
  useEffect(() => {
    if (!HAS_SESSION) return
    session()
      .then((s) => setOwner(s.state === 'signed-in' && s.role === 'owner'))
      .catch(() => setOwner(false))
  }, [])
  useEffect(() => {
    if (owner !== true) return
    void load()
    people()
      .then((v) => setEveryone(Array.isArray(v) ? v : []))
      .catch(() => setEveryone([]))
  }, [load, owner])

  const ready = typeof list === 'object' ? list : null
  const step = ready?.joining?.state
  const moving = step === 'open' || step === 'waiting' || step === 'approved'
  usePoll(load, moving ? 2_000 : 30_000, ready !== null)
  return {
    list: ready,
    why: !HAS_SESSION
      ? 'browser'
      : owner === false
        ? 'owner'
        : ready !== null
          ? null
          : ((list as string | undefined) ?? 'reading'),
    people: everyone,
    load,
  }
}

/** Why there is nothing to change here. */
export function NoList({ why, path }: { why: Paired['why']; path: string }) {
  if (why === null) return null
  if (why === 'browser')
    return <InBrowser path={path}>This takes your password, in a browser.</InBrowser>
  if (why === 'owner') return <Nothing>Only an owner can change this.</Nothing>
  if (why === 'reading') return <Nothing>Reading…</Nothing>
  return <Wrong>{why}</Wrong>
}

/** A paired device's access, on its own page. */
export function Access({ node, name }: { node: string; name: string }) {
  const paired = usePaired()
  const p = paired.list?.phones.find((x) => x.node === node) ?? null
  return (
    <Group title="Access" place="device/settings#Access">
      <NoList why={paired.why} path={`/devices/${node}?tab=settings`} />
      {p !== null && (
        <>
          <Setting name="Whose it is" wide>
            <span className="text-body text-muted-foreground">{p.username}</span>
          </Setting>
          <AccessRows p={p} name={name} onChanged={paired.load} own />
        </>
      )}
      {paired.list !== null && p === null && <Nothing>Its access has ended.</Nothing>}
    </Group>
  )
}

export function AccessRows({
  p,
  name,
  onChanged,
  own = false,
}: {
  p: Phone
  name: string
  /** Reads the list again; over once it is here. */
  onChanged: () => Promise<void>
  /** On the device's own page, which goes with its access. */
  own?: boolean
}) {
  const id = useId()
  const { run, busy, error, notice, what, clear } = useAction()
  const [raising, setRaising] = useState(false)
  const [password, setPassword] = useState('')
  const drop = () => {
    setRaising(false)
    setPassword('')
    clear()
  }
  useEsc(raising, drop)
  // The picker takes the focus back as it closes; the password is what is wanted next.
  const field = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (!raising) return
    const t = setTimeout(() => field.current?.focus(), 60)
    return () => clearTimeout(t)
  }, [raising])

  const level = (to: Level, secret?: string) =>
    run(
      () =>
        post('phones/level', {
          id: p.id,
          level: to,
          ...(secret === undefined ? {} : { password: secret }),
        }),
      {
        what: 'level',
        invalidate: false,
        onDone: async () => {
          await onChanged()
          drop()
        },
      },
    )
  if (p.leaving) return <Nothing>Its access has ended. Its tunnel is still being removed.</Nothing>
  return (
    <>
      <Setting
        name="What it can do"
        wide
        wrong={error !== null && what === 'level' ? error : undefined}
        below={
          raising && (
            <form
              className="mt-3 flex flex-col items-start gap-2 rounded-xl bg-raised p-4"
              onKeyDown={escOut(drop)}
              onSubmit={(e) => {
                e.preventDefault()
                level('act', password)
              }}
            >
              <label className="text-ui text-muted-foreground" htmlFor={id}>
                Your password, to let {name} act
              </label>
              <div className="flex flex-wrap items-center gap-2">
                <Input
                  ref={field}
                  id={id}
                  type="password"
                  value={password}
                  autoComplete="current-password"
                  className="w-64 max-w-full"
                  onChange={(e) => setPassword(e.target.value)}
                />
                <Button type="submit" disabled={busy || password === ''}>
                  {busy && what === 'level' ? 'Checking' : 'Let it act'}
                </Button>
                <Button type="button" variant="ghost" disabled={busy} onClick={drop}>
                  Cancel
                </Button>
              </div>
            </form>
          )
        }
      >
        <Picker
          aria-label={`What ${name} can do`}
          value={raising ? 'act' : (p.level ?? '')}
          placeholder="Can do nothing"
          options={LEVEL_OPTIONS}
          disabled={busy}
          busy={busy && !raising}
          failed={error !== null}
          className="w-44"
          onChange={(v) => {
            if (v === p.level) drop()
            else if (v === 'act') {
              clear()
              setRaising(true)
            } else level('look')
          }}
        />
      </Setting>
      <Costly
        name="End its access"
        what={notice ?? 'It stops working here at once.'}
        wrong={what === 'end' ? error : null}
        label="End access"
        doing="Ending it"
        cost={`${name} stops working at once, and any tunnel of its own is removed. To use it again, add it with a new code.`}
        busy={busy}
        danger
        onConfirm={() =>
          run(() => post('phones/revoke', { id: p.id }), {
            what: 'end',
            notice: (v) =>
              isRecord(v) && v.tunnelRemoved === true
                ? 'Its access has ended.'
                : 'Its access has ended. Its tunnel is still being removed.',
            onDone: onChanged,
            ...(own && client.phone === null ? { leaveTo: { to: '/devices' } } : {}),
          })
        }
      />
    </>
  )
}
