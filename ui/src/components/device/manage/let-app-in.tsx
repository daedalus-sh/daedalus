import { useNavigate } from '@tanstack/react-router'
import { type ReactNode, useEffect, useId, useRef, useState } from 'react'
import { post, session } from '../../../lib/browser-sign-in'
import { isRecord } from '../../../lib/is-record'
import { type Joining, LEVEL_OPTIONS, type Level } from '../../../lib/phones'
import { FIELD } from '../../access/frame'
import { ERROR_NOTE, FIELD_LABEL } from '../../settings/shared'
import { Button } from '../../ui/button'
import { Input } from '../../ui/input'
import { Picker } from '../../ui/picker'
import { useAction } from '../../use-action'

// "Sign in", pressed in the app of this same computer, opens this. The page makes the link
// and hands it to the app itself, so there is nothing to copy and no digits to compare: the link
// never leaves the computer, works once, and only for the app that has the name it asked with.

/** The app takes a second or two; after this it probably did not open. */
const SLOW_MS = 9_000

type Step = 'ask' | 'opening' | 'in'

export function LetAppIn({
  app,
  joining,
  onChanged,
  onByHand,
}: {
  app: string
  joining: Joining | null
  onChanged: () => Promise<void>
  /** The link did not open the app: the ordinary way, with a code. */
  onByHand: () => void
}) {
  const ids = { level: useId(), password: useId() }
  const navigate = useNavigate()
  const [level, setLevel] = useState<Level>('act')
  const [password, setPassword] = useState('')
  const [offer, setOffer] = useState<string | null>(null)
  const [step, setStep] = useState<Step>('ask')
  const [slow, setSlow] = useState(false)
  const [other, setOther] = useState(false)
  const { run, busy, error } = useAction()
  const mine = joining !== null && joining.id === offer ? joining : null

  const approve = (j: Joining, key: string) =>
    run(() => post('phones/approve', { id: j.id, key, password }), {
      invalidate: false,
      onDone: () => {
        setPassword('')
        setStep('in')
        return onChanged()
      },
    })

  // The app has answered with the link: once for each answer, not for each read of it.
  const answered = useRef<string | null>(null)
  useEffect(() => {
    if (step !== 'opening' || mine?.state !== 'waiting' || mine.phone === null) return
    if (answered.current === mine.phone.key) return
    answered.current = mine.phone.key
    if (mine.phone.name === app) approve(mine, mine.phone.key)
    else setOther(true)
  })
  useEffect(() => {
    if (step !== 'opening') return
    const t = setTimeout(() => setSlow(true), SLOW_MS)
    return () => clearTimeout(t)
  }, [step])

  const letIn = () => {
    // Asked again after a wrong password: the app is still waiting.
    if (mine?.state === 'waiting' && mine.phone !== null) return approve(mine, mine.phone.key)
    run(
      async () => {
        const s = await session()
        if (s.state !== 'signed-in')
          throw new Error('Your sign-in ended here. Sign in again, then come back.')
        return post('phones/add', { username: s.username, level })
      },
      {
        invalidate: false,
        onDone: (v) => {
          if (!isRecord(v) || typeof v.id !== 'string' || typeof v.link !== 'string') return
          setOffer(v.id)
          setSlow(false)
          setStep('opening')
          window.location.assign(v.link)
          return onChanged()
        },
      },
    )
  }
  const leave = () => void navigate({ to: '/computers/manage', search: {}, replace: true })

  if (step === 'in')
    return (
      <Card title={`The app on ${app} is signed in`}>
        <p className="m-0 text-body text-muted-foreground">
          Go back to the app: it opens by itself. You can close this page.
        </p>
        <Button variant="outline" onClick={leave}>
          Done
        </Button>
      </Card>
    )
  const waiting = step === 'opening' && error === null && !other
  return (
    <Card title={`Sign in the app on ${app}`}>
      <p className="m-0 max-w-[34rem] text-pretty text-body text-muted-foreground">
        {waiting
          ? 'If the browser asks, let it open Daedalus.'
          : 'Your whole home opens in that app, and it stays signed in.'}
      </p>
      {waiting ? (
        <>
          <p className="m-0 text-body" role="status">
            {mine?.state === 'waiting' ? 'Signing it in' : 'Opening the app'}
          </p>
          {slow && (
            <div className="flex flex-wrap items-center gap-3 text-ui text-muted-foreground">
              Nothing opened?
              <Button size="sm" variant="outline" onClick={onByHand}>
                Use a code instead
              </Button>
            </div>
          )}
        </>
      ) : other ? (
        <>
          <p className={ERROR_NOTE}>
            Another computer answered, called {mine?.phone?.name ?? 'something else'}. It was not
            signed in.
          </p>
          {error !== null && <p className={ERROR_NOTE}>{error}</p>}
          <Button
            variant="outline"
            disabled={busy}
            onClick={() =>
              run(() => post('phones/decline', { id: offer ?? '' }), {
                invalidate: false,
                onDone: async () => {
                  await onChanged()
                  leave()
                },
              })
            }
          >
            {busy ? 'Closing' : 'Close'}
          </Button>
        </>
      ) : (
        <form
          className="flex w-full flex-col items-start gap-4"
          onSubmit={(e) => {
            e.preventDefault()
            letIn()
          }}
        >
          <div className="flex flex-wrap gap-4">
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
              {busy ? 'Signing in' : 'Sign in'}
            </Button>
            <Button type="button" variant="ghost" disabled={busy} onClick={leave}>
              Not now
            </Button>
          </div>
          {error !== null && <p className={ERROR_NOTE}>{error}</p>}
        </form>
      )}
    </Card>
  )
}

function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section
      className="mb-11 flex flex-col items-start gap-4 rounded-2xl bg-raised p-6 max-rail:p-5"
      data-place="computers/manage#Let this app in"
    >
      <h2 className="m-0 text-section">{title}</h2>
      {children}
    </section>
  )
}
