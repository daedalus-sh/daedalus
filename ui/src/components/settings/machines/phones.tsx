import { Fragment, useCallback, useEffect, useId, useState } from 'react'

import { accessoryOf } from '../../../lib/agent/accessory'
import { type Person, people, post, session } from '../../../lib/browser-sign-in'
import type { Machine } from '../../../lib/dashboard/machines'
import { isRecord } from '../../../lib/is-record'
import {
  LEVEL_OPTIONS,
  type Level,
  type Phone,
  type Phones as PhoneList,
  phones,
} from '../../../lib/phones'
import { Ago } from '../../ago'
import { ArmedConfirm } from '../../armed-confirm'
import { usePoll } from '../../poll'
import { CELL_NAME, CELL_SUB, TABLE_ROW } from '../../table'
import { Button } from '../../ui/button'
import { Input } from '../../ui/input'
import { Picker } from '../../ui/picker'
import { useAction } from '../../use-action'
import { useArmed } from '../../use-armed'
import {
  ASIDE,
  Band,
  CONTROL_H,
  ERROR_NOTE,
  FIELD_LABEL,
  INSET,
  NOTE_SHOWN,
  Section,
} from '../shared'
import { AddPhone } from './add-phone'
import { MachineRow } from './machine-section'
import { WatchRow } from './watch'

// Every phone and tablet, under the person it belongs to: the ones that
// joined with a code (lib/phones.ts), then the ones from before codes had an
// approval, which are rows of the machines table (lib/agent/light.ts) and
// keep that row, its watch and its Revoke.

const REVOKE_MS = 10_000

export function Phones({
  old,
  lanDomain,
  openId,
}: {
  old: Machine[]
  lanDomain: string
  openId: string | undefined
}) {
  const [list, setList] = useState<PhoneList | string>()
  const [everyone, setEveryone] = useState<Person[]>([])

  const load = useCallback(
    () =>
      phones()
        .then((v) => setList('ok' in v ? v.reason : v))
        .catch(() => setList('The controller did not answer.')),
    [],
  )
  // The door answers an owner alone, so ask who is here first.
  const [owner, setOwner] = useState<boolean>()
  useEffect(() => {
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

  const count = (ready?.phones.length ?? 0) + old.length
  const byPerson = [...(ready?.phones ?? [])].sort(
    (a, b) => a.username.localeCompare(b.username) || a.name.localeCompare(b.name),
  )
  return (
    <Section
      id="phones"
      title="Phones and tablets"
      description="A phone scans a code and you approve it here. Its keys are made on the phone, and it reaches the box through a tunnel of its own."
      aside={count === 0 ? undefined : `${String(count)} phone${count === 1 ? '' : 's'}`}
      body={
        <>
          {(byPerson.length > 0 || old.length > 0) && (
            <ul className="m-0 list-none p-0">
              {byPerson.map((p) => (
                <PhoneRow key={p.id} p={p} onChanged={load} />
              ))}
              {old.map((m) => {
                if (m.node === null) return null
                const watch = accessoryOf(m.node)
                return (
                  <Fragment key={m.node.id}>
                    <MachineRow
                      m={m}
                      lanDomain={lanDomain}
                      open={openId === m.node.id}
                      askSantree={false}
                    />
                    {watch !== null && <WatchRow w={watch} open={openId === watch.id} />}
                  </Fragment>
                )
              })}
            </ul>
          )}
          {owner === false ? (
            <Band>
              <p className={NOTE_SHOWN}>Sign in as an owner to add or remove a phone.</p>
            </Band>
          ) : list === undefined ? (
            <Band>
              <p className={NOTE_SHOWN}>Reading…</p>
            </Band>
          ) : ready === null ? (
            <Band>
              <p className={ERROR_NOTE}>{String(list)}</p>
            </Band>
          ) : (
            <AddPhone
              canAdd={ready.canAdd}
              joining={ready.joining}
              people={everyone}
              onChanged={load}
            />
          )}
        </>
      }
    />
  )
}

function PhoneRow({ p, onChanged }: { p: Phone; onChanged: () => void }) {
  const id = useId()
  const { run, busy, error, notice } = useAction()
  const [armed, arm, disarm] = useArmed(REVOKE_MS)
  const [raising, setRaising] = useState(false)
  const [password, setPassword] = useState('')

  const level = (to: Level, secret?: string) =>
    run(
      () =>
        post('phones/level', {
          id: p.id,
          level: to,
          ...(secret === undefined ? {} : { password: secret }),
        }),
      {
        invalidate: false,
        onDone: () => {
          setRaising(false)
          onChanged()
        },
      },
    )

  return (
    <li className={`${TABLE_ROW} flex flex-col gap-3 px-5 py-3`}>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <span className="flex min-w-0 flex-1 basis-48 flex-col">
          <span className={CELL_NAME}>{p.name}</span>
          <span className={CELL_SUB}>
            {p.username}
            {' · '}
            {p.leaving ? (
              'revoked, its tunnel is still being removed'
            ) : p.seenAt === null ? (
              'not used yet'
            ) : (
              <>
                last seen <Ago at={p.seenAt * 1000} />
              </>
            )}
          </span>
        </span>
        {!p.leaving && (
          <>
            <Picker
              aria-label={`What ${p.name} can do`}
              value={p.level ?? ''}
              placeholder="Can do nothing"
              options={LEVEL_OPTIONS}
              disabled={busy}
              className={`${CONTROL_H} w-44`}
              onChange={(v) => {
                if (v === p.level) return
                if (v === 'act') setRaising(true)
                else level('look')
              }}
            />
            <Button size="sm" variant="outline" disabled={busy || armed} onClick={arm}>
              Revoke
            </Button>
          </>
        )}
      </div>
      {raising && (
        <form
          className={`${INSET} flex flex-col items-start gap-2`}
          onSubmit={(e) => {
            e.preventDefault()
            level('act', password)
            setPassword('')
          }}
        >
          <label className={FIELD_LABEL} htmlFor={id}>
            Your password, to let {p.name} act
          </label>
          <div className="flex flex-wrap items-center gap-2">
            <Input
              id={id}
              type="password"
              value={password}
              autoComplete="current-password"
              className={`${CONTROL_H} w-64`}
              onChange={(e) => setPassword(e.target.value)}
            />
            <Button type="submit" size="sm" disabled={busy || password === ''}>
              Let it act
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => {
                setRaising(false)
                setPassword('')
              }}
            >
              Cancel
            </Button>
          </div>
        </form>
      )}
      {armed && (
        <ArmedConfirm
          ms={REVOKE_MS}
          className={`${INSET} flex flex-col gap-2`}
          costClassName={NOTE_SHOWN}
          noteClassName={ASIDE}
          cost={`${p.name} stops working at once and its tunnel is removed. To use it again, add it with a new code.`}
          confirm="Revoke"
          disabled={busy}
          onConfirm={() => {
            disarm()
            run(() => post('phones/revoke', { id: p.id }), {
              invalidate: false,
              notice: (v) =>
                isRecord(v) && v.tunnelRemoved === true
                  ? 'Revoked.'
                  : 'Revoked. Its tunnel is still being removed.',
              onDone: onChanged,
            })
          }}
          onCancel={disarm}
        />
      )}
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      {notice !== null && <p className={NOTE_SHOWN}>{notice}</p>}
    </li>
  )
}
