import { createFileRoute } from '@tanstack/react-router'
import { KeyRoundIcon } from 'lucide-react'
import { useEffect, useId, useState } from 'react'
import { AccessCard, FIELD, Off, useSession, Waiting } from '../components/access/frame'
import { ERROR_NOTE, FIELD_LABEL, NOTE_SHOWN } from '../components/settings/shared'
import { Button } from '../components/ui/button'
import { Input } from '../components/ui/input'
import { useAction } from '../components/use-action'
import { post } from '../lib/browser-sign-in'

// The controller's own sign-in (wave 6.4.2): a username and a password the
// controller checks, with no identity provider in the way. Beside /login,
// never instead of it. Leaving is a full page load, like /login's.

export const Route = createFileRoute('/access/sign-in')({ component: SignInPage })

function SignInPage() {
  const [me] = useSession()
  useEffect(() => {
    if (me?.state === 'signed-in') window.location.assign('/access')
  }, [me])

  return (
    <AccessCard title="Sign in" lede="This controller's own sign-in.">
      {me === undefined || me.state === 'signed-in' ? (
        <Waiting />
      ) : me.state === 'off' ? (
        <Off reason={me.reason} />
      ) : (
        <>
          {!me.ownerExists && (
            <p className={NOTE_SHOWN}>
              This site has no owner yet. <a href="/access/setup">Set up the first owner</a> with a
              code from the host.
            </p>
          )}
          <SignInForm />
          <p className={NOTE_SHOWN}>
            Lost every device, or the password? <a href="/access/recover">Recover access</a>.
          </p>
        </>
      )}
    </AccessCard>
  )
}

function SignInForm() {
  const ids = { user: useId(), pass: useId() }
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const { run, busy, error } = useAction()

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        run(() => post('sign-in', { username, password }), {
          invalidate: false,
          onDone: () => {
            setPassword('')
            window.location.assign('/access')
          },
        })
      }}
    >
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={ids.user}>
          Username
        </label>
        <Input
          id={ids.user}
          value={username}
          autoComplete="username"
          onChange={(e) => setUsername(e.target.value)}
        />
      </div>
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={ids.pass}>
          Password
        </label>
        <Input
          id={ids.pass}
          type="password"
          value={password}
          autoComplete="current-password"
          onChange={(e) => setPassword(e.target.value)}
        />
      </div>
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      <Button
        type="submit"
        className="mt-1 w-full"
        disabled={busy || username === '' || password === ''}
      >
        <KeyRoundIcon aria-hidden="true" />
        Sign in
      </Button>
    </form>
  )
}
