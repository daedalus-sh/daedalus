import { useEffect, useId, useState } from 'react'

import { type Person, post, session } from '../../../lib/browser-sign-in'
import { isRecord } from '../../../lib/is-record'
import { type Joining, LEVEL_OPTIONS, type Level, qrPath } from '../../../lib/phones'
import { FIELD } from '../../access/frame'
import { Until } from '../../ago'
import { Button } from '../../ui/button'
import { Input } from '../../ui/input'
import { Picker } from '../../ui/picker'
import { useAction } from '../../use-action'
import { ASIDE, Band, CONTROL_H, ERROR_NOTE, FIELD_LABEL, NOTE_SHOWN } from '../shared'

// How a phone, or the Daedalus app on a computer, joins: a code to scan or
// paste, six digits to compare, and the owner's password. The controller holds every rule (agent/src/service/
// web/access/phones.rs); this draws where the request stands.
//
// The code is a secret. It lives in this component's state alone: a page
// loaded again cannot show it, and asks for a new one.

type Offer = { id: string; link: string }

const BODY = 'flex min-w-0 flex-1 basis-56 flex-col items-start gap-2'

export function AddPhone({
  tunnels,
  joining,
  people,
  onChanged,
}: {
  tunnels: boolean
  joining: Joining | null
  people: Person[]
  onChanged: () => void
}) {
  const [offer, setOffer] = useState<Offer | null>(null)
  const [seen, setSeen] = useState<string | null>(null)

  // Used, answered or run out: the code is worth nothing now.
  const open = joining?.state === 'open' && offer?.id === joining.id
  const mine = offer?.id
  useEffect(() => {
    if (joining !== null && joining.id === mine && joining.state !== 'open') setOffer(null)
  }, [joining, mine])

  if (joining !== null && open && offer !== null) {
    return <Code joining={joining} link={offer.link} onChanged={onChanged} />
  }
  if (joining?.state === 'waiting' && joining.phone !== null) {
    return (
      <Approve key={joining.id} joining={joining} phone={joining.phone} onChanged={onChanged} />
    )
  }
  if (joining?.state === 'approved') {
    return <Approved joining={joining} onChanged={onChanged} />
  }
  return (
    <>
      {joining !== null && joining.state !== 'open' && seen !== joining.id && (
        <Band>
          <p className={NOTE_SHOWN}>
            {joining.state === 'joined'
              ? `${joining.phone?.name ?? 'The device'} has joined.`
              : 'Declined. That device did not join.'}
          </p>
          <Button size="sm" variant="outline" onClick={() => setSeen(joining.id)}>
            Done
          </Button>
        </Band>
      )}
      <Ask
        tunnels={tunnels}
        people={people}
        onOffer={(o) => {
          setOffer(o)
          onChanged()
        }}
      />
    </>
  )
}

/** For whom, and what it may do. */
function Ask({
  tunnels,
  people,
  onOffer,
}: {
  tunnels: boolean
  people: Person[]
  onOffer: (o: Offer) => void
}) {
  const ids = { who: useId(), level: useId() }
  const [me, setMe] = useState('')
  const [who, setWho] = useState<string | null>(null)
  const [level, setLevel] = useState<Level>('look')
  const { run, busy, error } = useAction()

  useEffect(() => {
    session()
      .then((s) => setMe(s.state === 'signed-in' ? s.username : ''))
      .catch(() => setMe(''))
  }, [])

  const username = who ?? me
  const role = people.find((p) => p.username === username)?.role
  const add = () =>
    run(() => post('phones/add', { username, level }), {
      invalidate: false,
      onDone: (v) => {
        if (isRecord(v) && typeof v.id === 'string' && typeof v.link === 'string') {
          onOffer({ id: v.id, link: v.link })
        }
      },
    })

  return (
    <Band>
      <div className="flex flex-wrap items-end gap-3">
        {people.length > 1 && (
          <div className={FIELD}>
            <label className={FIELD_LABEL} htmlFor={ids.who}>
              Whose device
            </label>
            <Picker
              id={ids.who}
              value={username}
              options={people
                .filter((p) => !p.disabled)
                .map((p) => ({ value: p.username, label: p.username }))}
              onChange={setWho}
              className={`${CONTROL_H} w-40`}
            />
          </div>
        )}
        <div className={FIELD}>
          <label className={FIELD_LABEL} htmlFor={ids.level}>
            What it can do
          </label>
          <Picker
            id={ids.level}
            value={level}
            options={LEVEL_OPTIONS}
            onChange={(v) => setLevel(v as Level)}
            className={`${CONTROL_H} w-44`}
          />
        </div>
        <Button size="sm" disabled={busy || username === ''} onClick={add}>
          Add a device
        </Button>
      </div>
      {!tunnels && (
        <p className={NOTE_SHOWN}>
          This box makes no tunnels, so a phone cannot join. The app on a computer can, for this
          network alone.
        </p>
      )}
      {role !== undefined && role !== 'owner' && (
        <p className={NOTE_SHOWN}>
          The phone app works for owners only today. {username} is a {role}, so a phone would join
          and show nothing.
        </p>
      )}
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
    </Band>
  )
}

function Code({
  joining,
  link,
  onChanged,
}: {
  joining: Joining
  link: string
  onChanged: () => void
}) {
  const { run, busy, error, notice } = useAction()
  const { size, d } = qrPath(link)
  return (
    <Band>
      <div className="flex flex-wrap items-start gap-x-5 gap-y-3">
        <svg
          role="img"
          aria-label="The code to scan"
          viewBox={`0 0 ${String(size)} ${String(size)}`}
          shapeRendering="crispEdges"
          className="size-64 flex-none rounded-xl"
        >
          <rect width={size} height={size} fill="#fff" />
          <path d={d} fill="#000" />
        </svg>
        <div className={BODY}>
          <p className={NOTE_SHOWN}>
            <b className="font-medium text-foreground">
              First put the device on this box’s network, or turn on its VPN.
            </b>{' '}
            The first pairing cannot reach the box from anywhere else. After it, a phone or a Mac
            works from any network.
          </p>
          <p className={NOTE_SHOWN}>
            Scan this with Daedalus on a phone, or paste it as a link in Daedalus on a computer. It
            works once. Nothing joins until you approve it here.
          </p>
          <p className={`${ASIDE} m-0 tabular-nums`}>
            expires in <Until at={joining.expiresAt * 1000} />
          </p>
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() =>
                run(() => navigator.clipboard.writeText(link), {
                  invalidate: false,
                  notice: 'Copied. Send it only to the device it is for.',
                })
              }
            >
              Copy as a link
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() =>
                run(() => post('phones/decline', { id: joining.id }), {
                  invalidate: false,
                  onDone: onChanged,
                })
              }
            >
              Cancel
            </Button>
          </div>
          {notice !== null && <p className={NOTE_SHOWN}>{notice}</p>}
          {error !== null && <p className={ERROR_NOTE}>{error}</p>}
        </div>
      </div>
    </Band>
  )
}

/** Approved and not in yet: the approval can still be taken back. */
function Approved({ joining, onChanged }: { joining: Joining; onChanged: () => void }) {
  const { run, busy, error } = useAction()
  return (
    <Band>
      <div className={BODY}>
        <p className={NOTE_SHOWN}>
          Approved. {joining.phone?.name ?? 'The device'} is finishing by itself: keep its app open.
        </p>
        <div>
          <Button
            size="sm"
            variant="ghost"
            disabled={busy}
            onClick={() =>
              run(() => post('phones/decline', { id: joining.id }), {
                invalidate: false,
                onDone: onChanged,
              })
            }
          >
            Take it back
          </Button>
        </div>
        {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      </div>
    </Band>
  )
}

function Approve({
  joining,
  phone,
  onChanged,
}: {
  joining: Joining
  phone: { key: string; name: string; digits: string }
  onChanged: () => void
}) {
  const id = useId()
  const [password, setPassword] = useState('')
  const { run, busy, error } = useAction()
  const act = joining.level === 'act'
  return (
    <Band>
      <form
        className={BODY}
        onSubmit={(e) => {
          e.preventDefault()
          run(() => post('phones/approve', { id: joining.id, key: phone.key, password }), {
            invalidate: false,
            onDone: onChanged,
          })
          setPassword('')
        }}
      >
        <p className={NOTE_SHOWN}>
          <strong className="text-foreground">{phone.name}</strong> wants to join
          {joining.username !== null && ` as ${joining.username}’s device`}. It will be able to{' '}
          {act ? 'look and act' : 'look'}.
        </p>
        <p className="m-0 font-mono text-[1.75rem] text-foreground tabular-nums leading-tight tracking-[0.12em]">
          {phone.digits}
        </p>
        <p className={NOTE_SHOWN}>
          Approve only if the device in front of you shows these digits. If it shows others, or an
          error, someone else used the code: decline.
        </p>
        <div className={FIELD}>
          <label className={FIELD_LABEL} htmlFor={id}>
            Your password
          </label>
          <Input
            id={id}
            type="password"
            value={password}
            autoComplete="current-password"
            className={`${CONTROL_H} w-64`}
            onChange={(e) => setPassword(e.target.value)}
          />
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="submit" size="sm" disabled={busy || password === ''}>
            The digits match, approve
          </Button>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={busy}
            onClick={() =>
              run(() => post('phones/decline', { id: joining.id }), {
                invalidate: false,
                onDone: onChanged,
              })
            }
          >
            Decline
          </Button>
          <span className={`${ASIDE} tabular-nums`}>
            expires in <Until at={joining.expiresAt * 1000} />
          </span>
        </div>
        {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      </form>
    </Band>
  )
}
