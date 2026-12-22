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
import { HAS_SESSION, InBrowser } from '../../in-browser'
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

// Every phone, tablet and computer's app, one row each with its facts and its watch: a row of
// machine.list (lib/agent/light.ts), whichever way it joined. What a phone
// paired with a code may do, and its Revoke, are an owner's and come from
// their own list (lib/phones.ts), joined here by machine id. One from before
// codes keeps a machine's decision.

const REVOKE_MS = 10_000

export function Phones({
  rows,
  lanDomain,
  openId,
}: {
  rows: Machine[]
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

  const access = (id: string) => ready?.phones.find((p) => p.node === id && !p.leaving) ?? null
  const known = new Set(rows.map((m) => m.node?.id))
  // Revoked and still being cleaned up, or joined and not heard from yet.
  const rest = (ready?.phones ?? []).filter((p) => p.leaving || !known.has(p.node))
  const count = rows.length + rest.length
  return (
    <Section
      id="phones"
      title="Phones and apps"
      description="A phone, or Daedalus on a computer, joins with a code and you approve it here. Its keys are made on the device and never leave it."
      aside={count === 0 ? undefined : `${String(count)} device${count === 1 ? '' : 's'}`}
      body={
        <>
          {count > 0 && (
            <ul className="m-0 list-none p-0">
              {rows.map((m) => {
                if (m.node === null) return null
                const watch = accessoryOf(m.node)
                const paired = m.node.paired === true
                const p = paired ? access(m.node.id) : null
                return (
                  <Fragment key={m.node.id}>
                    <MachineRow
                      m={m}
                      lanDomain={lanDomain}
                      open={openId === m.node.id}
                      askSantree={false}
                      access={
                        paired
                          ? {
                              who: p?.username ?? null,
                              controls: p !== null && <Access key={p.id} p={p} onChanged={load} />,
                            }
                          : undefined
                      }
                    />
                    {watch !== null && (
                      <WatchRow w={watch} open={openId === watch.id} fixed={paired} />
                    )}
                  </Fragment>
                )
              })}
              {rest.map((p) => (
                <li key={p.id} className={`${TABLE_ROW} flex flex-col gap-3 px-5 py-3`}>
                  <span className="flex min-w-0 flex-col">
                    <span className={CELL_NAME}>{p.name}</span>
                    <span className={CELL_SUB}>
                      {p.username}
                      {p.leaving ? (
                        ' · revoked, its tunnel is still being removed'
                      ) : p.seenAt === null ? (
                        ' · not used yet'
                      ) : (
                        <>
                          {' · last seen '}
                          <Ago at={p.seenAt * 1000} />
                        </>
                      )}
                    </span>
                  </span>
                  {!p.leaving && <Access p={p} onChanged={load} />}
                </li>
              ))}
            </ul>
          )}
          {!HAS_SESSION ? (
            <Band>
              <InBrowser path="/settings?tab=machines">
                Adding and removing devices takes your password, in a browser.
              </InBrowser>
            </Band>
          ) : owner === false ? (
            <Band>
              <p className={NOTE_SHOWN}>Sign in as an owner to add or remove a device.</p>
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
              tunnels={ready.tunnels}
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

/** What a phone may do, and its Revoke: an owner's to change. */
function Access({ p, onChanged }: { p: Phone; onChanged: () => void }) {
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
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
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
          cost={`${p.name} stops working at once, and any tunnel of its own is removed. To use it again, add it with a new code.`}
          confirm="Revoke"
          disabled={busy}
          onConfirm={() => {
            disarm()
            run(() => post('phones/revoke', { id: p.id }), {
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
    </div>
  )
}
