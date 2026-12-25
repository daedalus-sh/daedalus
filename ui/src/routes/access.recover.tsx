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
import { consolePrints, homeOf, post, recoveryKeyOf } from '../lib/browser-sign-in'

// The way back in after losing every device, open to a browser with no session: an owner's recovery
// key, or a one-time code the server shows on its own screen (or over SSH). Either sets a new
// password, ends every earlier session of that owner's and hands out the next recovery key, shown
// here once. Nothing here asks the identity provider.

export const Route = createFileRoute('/access/recover')({ component: RecoverPage })

type Done = (answer: unknown) => void

function RecoverPage() {
  const [me] = useSession()
  const [by, setBy] = useState<'key' | 'code'>('key')
  const [next, setNext] = useState<{ key: string; to: string } | null>(null)
  const done: Done = (v) => {
    const key = recoveryKeyOf(v)
    if (key !== null) setNext({ key, to: homeOf(v) })
    else window.location.assign(homeOf(v))
  }

  if (next !== null)
    return (
      <Gate title="Your next recovery key" place="frame/sign-in/recover#Recover">
        <ShownOnce value={next.key} onDone={() => window.location.assign(next.to)} />
      </Gate>
    )
  return (
    <Gate
      title="Back in"
      lede={
        by === 'key'
          ? 'With the recovery key you stored.'
          : 'With a code from the home computer itself. It works once, for ten minutes.'
      }
      place="frame/sign-in/recover#Recover"
    >
      {me === undefined ? (
        <Waiting />
      ) : me.state === 'off' ? (
        <Off reason={me.reason} />
      ) : (
        <>
          {by === 'key' ? <KeyForm onDone={done} /> : <CodeForm onDone={done} />}
          <GateLinks>
            <button
              type="button"
              className="cursor-pointer border-0 bg-transparent py-2 text-muted-foreground underline decoration-faint underline-offset-[3px] hover:text-foreground"
              onClick={() => setBy(by === 'key' ? 'code' : 'key')}
            >
              {by === 'key' ? 'I have no key' : 'I have a key'}
            </button>
            <a href="/access/sign-in">Sign in</a>
          </GateLinks>
        </>
      )}
    </Gate>
  )
}

function KeyForm({ onDone }: { onDone: Done }) {
  const [key, setKey] = useState('')
  const [password, setPassword] = useState('')
  const { run, busy, error } = useAction()
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        run(() => post('recover/key', { key, password }), { invalidate: false, onDone })
      }}
    >
      <TextField
        label="Recovery key"
        autoComplete="off"
        className="font-mono"
        value={key}
        onValue={setKey}
      />
      <NewPassword value={password} set={setPassword} />
      <GateError>{error}</GateError>
      <Button
        type="submit"
        size="lg"
        className="mt-2 w-full"
        disabled={busy || key === '' || password === ''}
      >
        {busy ? 'Checking' : 'Go in'}
      </Button>
    </form>
  )
}

function CodeForm({ onDone }: { onDone: Done }) {
  const [prints, setPrints] = useState(false)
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
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        run(() => post('recover/console', { code, username, password }), {
          invalidate: false,
          onDone,
        })
      }}
    >
      {prints && (
        <>
          <Button
            type="button"
            variant="outline"
            size="lg"
            disabled={ask.busy}
            onClick={() =>
              ask.run(() => post('recover/console-print'), {
                invalidate: false,
                notice: 'The code is on the screen of your home.',
              })
            }
          >
            {ask.busy ? 'Asking your home' : 'Show a code on your home’s screen'}
          </Button>
          <GateError>{ask.error}</GateError>
          {ask.notice !== null && (
            <p role="status" className="m-0 text-ui">
              {ask.notice}
            </p>
          )}
        </>
      )}
      <div className="flex flex-col gap-1.5 text-left text-ui text-muted-foreground">
        {prints ? 'Or run this on it, over SSH' : 'Run this on the home computer'}
        <Shell>sudo daedalus-access-console</Shell>
      </div>
      <TextField
        label="The code"
        autoComplete="off"
        className="font-mono"
        value={code}
        onValue={setCode}
      />
      <TextField
        label="User name of the owner"
        autoComplete="username"
        autoCapitalize="none"
        value={username}
        onValue={setUsername}
      />
      <NewPassword value={password} set={setPassword} />
      <GateError>{error}</GateError>
      <Button
        type="submit"
        size="lg"
        className="mt-2 w-full"
        disabled={busy || code === '' || username === '' || password === ''}
      >
        {busy ? 'Checking' : 'Go in'}
      </Button>
    </form>
  )
}

function NewPassword({ value, set }: { value: string; set: (v: string) => void }) {
  return (
    <TextField
      label="New password"
      type="password"
      autoComplete="new-password"
      hint={PASSWORD_HINT}
      value={value}
      onValue={set}
    />
  )
}
