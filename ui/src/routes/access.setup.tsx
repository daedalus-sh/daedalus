import { createFileRoute } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import {
  Gate,
  GateError,
  GateLinks,
  Off,
  Shell,
  useSession,
  Waiting,
} from '../components/access/frame'
import { PASSWORD_HINT } from '../components/access/own-password'
import { ShownOnce } from '../components/access/shown-once'
import { TextField } from '../components/settings/parts'
import { Button } from '../components/ui/button'
import { useAction } from '../components/use-action'
import { homeOf, post, recoveryKeyOf } from '../lib/browser-sign-in'

// The first owner. The proof is a code made on the server (`daedalus-access-setup`), never this
// browser's address or another sign-in: whoever can run it there may own the home. The answer
// carries the owner's first recovery key, shown here once.

export const Route = createFileRoute('/access/setup')({ component: SetupPage })

function SetupPage() {
  const [me] = useSession()
  const [done, setDone] = useState<{ key: string; to: string } | null>(null)
  useEffect(() => {
    if (me?.state === 'signed-in') window.location.assign('/access')
  }, [me])

  if (done !== null)
    return (
      <Gate title="Your recovery key" place="frame/sign-in/setup#First owner">
        <ShownOnce value={done.key} onDone={() => window.location.assign(done.to)} />
      </Gate>
    )
  const taken = me?.state === 'signed-out' && me.ownerExists
  return (
    <Gate
      title="Welcome"
      lede={
        taken
          ? 'This home has an owner already.'
          : 'You are the first here, so you become the owner.'
      }
      place="frame/sign-in/setup#First owner"
    >
      {me === undefined || me.state === 'signed-in' ? (
        <Waiting />
      ) : me.state === 'off' ? (
        <Off reason={me.reason} />
      ) : taken ? (
        <GateLinks>
          <a href="/access/sign-in">Sign in</a>
        </GateLinks>
      ) : (
        <SetupForm onDone={(key, to) => setDone({ key, to })} />
      )}
    </Gate>
  )
}

function SetupForm({ onDone }: { onDone: (key: string, to: string) => void }) {
  const [code, setCode] = useState('')
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const { run, busy, error } = useAction()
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
            if (first !== null) onDone(first, homeOf(v))
            else window.location.assign(homeOf(v))
          },
        })
      }}
    >
      <TextField
        label="User name"
        autoComplete="username"
        autoCapitalize="none"
        value={username}
        onValue={setUsername}
      />
      <TextField
        label="Password"
        type="password"
        autoComplete="new-password"
        hint={PASSWORD_HINT}
        value={password}
        onValue={setPassword}
      />
      <TextField
        label="The code from your home"
        autoComplete="off"
        className="font-mono"
        hint="It works once, for ten minutes. On the home computer, run"
        value={code}
        onValue={setCode}
      />
      <Shell>sudo daedalus-access-setup</Shell>
      <GateError>{error}</GateError>
      <Button
        type="submit"
        size="lg"
        className="mt-2 w-full"
        disabled={busy || code === '' || username === '' || password === ''}
      >
        {busy ? 'Checking' : 'Become the owner'}
      </Button>
    </form>
  )
}
