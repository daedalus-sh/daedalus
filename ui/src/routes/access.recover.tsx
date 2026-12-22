import { createFileRoute } from '@tanstack/react-router'
import { LifeBuoyIcon, MonitorIcon } from 'lucide-react'
import { useEffect, useId, useState } from 'react'
import { AccessCard, FIELD, Off, useSession, Waiting } from '../components/access/frame'
import { ShownOnce } from '../components/access/shown-once'
import { ERROR_NOTE, FIELD_LABEL, Mono, NOTE_SHOWN } from '../components/settings/shared'
import { Button } from '../components/ui/button'
import { Input } from '../components/ui/input'
import { useAction } from '../components/use-action'
import { consolePrints, post, recoveryKeyOf } from '../lib/browser-sign-in'

// The way back in after losing every device (wave 6.4.4), open to a fresh
// browser with no session: an owner's recovery key, or a one-time code the
// box prints on its own screen (or over SSH, `sudo daedalus-access-console`).
// Either sets a new password, ends every earlier session of that owner's and
// hands out the next recovery key, shown here once. Nothing here asks the
// identity provider: the controller checks both itself.

export const Route = createFileRoute('/access/recover')({ component: RecoverPage })

function RecoverPage() {
  const [me] = useSession()
  const [next, setNext] = useState<string | null>(null)

  return (
    <AccessCard
      title="Recover access"
      lede="For an owner who has lost every signed-in device or their password."
    >
      {me === undefined ? (
        <Waiting />
      ) : me.state === 'off' ? (
        <Off reason={me.reason} />
      ) : next !== null ? (
        <ShownOnce
          value={next}
          done="Continue to the account"
          onDone={() => window.location.assign('/access')}
        />
      ) : (
        <>
          <KeyForm onDone={setNext} />
          <ConsoleForm onDone={setNext} />
          <p className={NOTE_SHOWN}>
            <a href="/access/sign-in">Back to sign-in</a>
          </p>
        </>
      )}
    </AccessCard>
  )
}

/** What the next recovery key is to the page: shown once, then gone. */
type Next = (key: string) => void

function NewPassword({ id, value, set }: { id: string; value: string; set: (v: string) => void }) {
  return (
    <div className={FIELD}>
      <label className={FIELD_LABEL} htmlFor={id}>
        New password (12 or more characters)
      </label>
      <Input
        id={id}
        type="password"
        value={value}
        autoComplete="new-password"
        onChange={(e) => set(e.target.value)}
      />
    </div>
  )
}

function KeyForm({ onDone }: { onDone: Next }) {
  const ids = { key: useId(), pass: useId() }
  const [key, setKey] = useState('')
  const [password, setPassword] = useState('')
  const { run, busy, error } = useAction()

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        run(() => post('recover/key', { key, password }), {
          invalidate: false,
          onDone: (v) => {
            setKey('')
            setPassword('')
            const next = recoveryKeyOf(v)
            if (next !== null) onDone(next)
            else window.location.assign('/access')
          },
        })
      }}
    >
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={ids.key}>
          Recovery key
        </label>
        <Input
          id={ids.key}
          value={key}
          autoComplete="off"
          spellCheck={false}
          className="font-mono"
          onChange={(e) => setKey(e.target.value)}
        />
      </div>
      <NewPassword id={ids.pass} value={password} set={setPassword} />
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      <Button type="submit" className="w-full" disabled={busy || key === '' || password === ''}>
        <LifeBuoyIcon aria-hidden="true" />
        Recover with the key
      </Button>
    </form>
  )
}

function ConsoleForm({ onDone }: { onDone: Next }) {
  const ids = { code: useId(), user: useId(), pass: useId() }
  const [prints, setPrints] = useState<boolean>()
  const [code, setCode] = useState('')
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const ask = useAction()
  const { run, busy, error } = useAction()
  useEffect(() => {
    consolePrints()
      .then(setPrints)
      .catch(() => setPrints(false))
  }, [])

  return (
    <form
      className="flex flex-col gap-4 border-hairline border-t pt-5"
      onSubmit={(e) => {
        e.preventDefault()
        run(() => post('recover/console', { code, username, password }), {
          invalidate: false,
          onDone: (v) => {
            setCode('')
            setPassword('')
            const next = recoveryKeyOf(v)
            if (next !== null) onDone(next)
            else window.location.assign('/access')
          },
        })
      }}
    >
      <p className={NOTE_SHOWN}>
        No key? A one-time code from the box itself works for ten minutes.{' '}
        {prints ? 'Ask for one on its screen, or ' : 'On the box, '}run{' '}
        <Mono>sudo daedalus-access-console</Mono>
        {prints ? ' over SSH.' : '.'}
      </p>
      {prints && (
        <Button
          type="button"
          variant="outline"
          disabled={ask.busy}
          onClick={() =>
            ask.run(() => post('recover/console-print'), {
              invalidate: false,
              notice: "A code is on the box's screen.",
            })
          }
        >
          <MonitorIcon aria-hidden="true" />
          Show a code on the box's screen
        </Button>
      )}
      {ask.error !== null && <p className={ERROR_NOTE}>{ask.error}</p>}
      {ask.notice !== null && <p className={NOTE_SHOWN}>{ask.notice}</p>}
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={ids.code}>
          Console code
        </label>
        <Input
          id={ids.code}
          value={code}
          autoComplete="off"
          spellCheck={false}
          className="font-mono"
          onChange={(e) => setCode(e.target.value)}
        />
      </div>
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={ids.user}>
          Owner's username
        </label>
        <Input
          id={ids.user}
          value={username}
          autoComplete="username"
          onChange={(e) => setUsername(e.target.value)}
        />
      </div>
      <NewPassword id={ids.pass} value={password} set={setPassword} />
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      <Button
        type="submit"
        className="w-full"
        disabled={busy || code === '' || username === '' || password === ''}
      >
        <LifeBuoyIcon aria-hidden="true" />
        Recover with the code
      </Button>
    </form>
  )
}
