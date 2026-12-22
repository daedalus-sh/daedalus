import { createFileRoute } from '@tanstack/react-router'
import { KeyRoundIcon } from 'lucide-react'
import { useEffect, useId, useState } from 'react'
import { AccessCard, FIELD, Off, useSession, Waiting } from '../components/access/frame'
import { ShownOnce } from '../components/access/shown-once'
import { ERROR_NOTE, FIELD_LABEL, Mono, NOTE_SHOWN } from '../components/settings/shared'
import { Button } from '../components/ui/button'
import { Input } from '../components/ui/input'
import { useAction } from '../components/use-action'
import { post, recoveryKeyOf } from '../lib/browser-sign-in'

// The first owner of the controller's own sign-in (wave 6.4.2). The proof is
// a code minted on the host (`daedalus-access-setup`), never this browser's
// address or another sign-in: whoever can run it there may own the site.
// The answer carries the owner's first recovery key (wave 6.4.4), shown here
// once before the account page.

export const Route = createFileRoute('/access/setup')({ component: SetupPage })

function SetupPage() {
  const [me] = useSession()
  useEffect(() => {
    if (me?.state === 'signed-in') window.location.assign('/access')
  }, [me])

  return (
    <AccessCard
      title="Set up the first owner"
      lede={
        <>
          On the host, run <Mono>sudo daedalus-access-setup</Mono>. It prints a code that works
          once, for ten minutes.
        </>
      }
    >
      {me === undefined || me.state === 'signed-in' ? (
        <Waiting />
      ) : me.state === 'off' ? (
        <Off reason={me.reason} />
      ) : me.ownerExists ? (
        <p className={NOTE_SHOWN}>
          This site already has an owner. <a href="/access/sign-in">Sign in</a> instead.
        </p>
      ) : (
        <SetupForm />
      )}
    </AccessCard>
  )
}

function SetupForm() {
  const ids = { code: useId(), user: useId(), pass: useId() }
  const [code, setCode] = useState('')
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [key, setKey] = useState<string | null>(null)
  const { run, busy, error } = useAction()

  if (key !== null) {
    return (
      <ShownOnce
        value={key}
        done="Continue to the account"
        onDone={() => window.location.assign('/access')}
      />
    )
  }
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        run(() => post('setup', { code, username, password }), {
          invalidate: false,
          onDone: (v) => {
            setPassword('')
            const first = recoveryKeyOf(v)
            if (first !== null) setKey(first)
            else window.location.assign('/access')
          },
        })
      }}
    >
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={ids.code}>
          Setup code
        </label>
        <Input
          id={ids.code}
          value={code}
          autoComplete="off"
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
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={ids.pass}>
          Password (12 or more characters)
        </label>
        <Input
          id={ids.pass}
          type="password"
          value={password}
          autoComplete="new-password"
          onChange={(e) => setPassword(e.target.value)}
        />
      </div>
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      <Button
        type="submit"
        className="mt-1 w-full"
        disabled={busy || code === '' || username === '' || password === ''}
      >
        <KeyRoundIcon aria-hidden="true" />
        Create the owner and sign in
      </Button>
    </form>
  )
}
