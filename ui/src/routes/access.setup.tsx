import { createFileRoute } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import {
  Gate,
  GateError,
  GateLinks,
  Off,
  OtherWay,
  Shell,
  useSession,
  Waiting,
} from '../components/access/frame'
import { PASSWORD_HINT } from '../components/access/own-password'
import { TextField } from '../components/settings/parts'
import { Button } from '../components/ui/button'
import { useAction } from '../components/use-action'
import { homeOf, post } from '../lib/browser-sign-in'
import { makePasskey, TAKES_PASSKEYS } from '../lib/passkey'

// The first owner. The proof is a code made on the home computer, by its window or by
// `daedalus-access-setup`, never this browser's address or another sign-in: whoever can make one
// there may own the home.

export const Route = createFileRoute('/access/setup')({ component: SetupPage })

function SetupPage() {
  const [me] = useSession()
  useEffect(() => {
    if (me?.state === 'signed-in') window.location.assign('/access')
  }, [me])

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
        <SetupForm />
      )}
    </Gate>
  )
}

type Way = 'passkey' | 'password'

/** What a sign-in takes for a name: "Ana María" is `ana-maria`. */
export const userNameOf = (name: string): string =>
  name
    .normalize('NFD')
    .replace(/\p{M}/gu, '')
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, '-')
    .replace(/^[^a-z0-9]+|-+$/g, '')
    .slice(0, 32)

/** The code, when the home's own window or its command opened this page: after the `#`. */
const given = () => (typeof window === 'undefined' ? '' : window.location.hash.slice(1))

function SetupForm() {
  const [sent] = useState(given)
  const [code, setCode] = useState(sent)
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [way, setWay] = useState<Way>(TAKES_PASSKEYS ? 'passkey' : 'password')
  const { run, busy, error } = useAction()
  const username = userNameOf(name)
  const make = async () => {
    if (way === 'password') return post('setup', { code, username, password })
    const passkey = await makePasskey(username, { code })
    if (typeof passkey === 'string') return post('setup', { code, username, passkey })
    if (passkey.error === 'cannot') setWay('password')
    return passkey
  }
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        run(make, {
          invalidate: false,
          onDone: (v) => {
            setPassword('')
            window.location.assign(homeOf(v))
          },
        })
      }}
    >
      <TextField
        label="Your name"
        autoComplete="username"
        autoFocus
        hint={
          name === '' || username === name
            ? undefined
            : username.length < 2
              ? 'Use two letters or more, from a to z.'
              : `You sign in as ${username}.`
        }
        value={name}
        onValue={setName}
      />
      {way === 'password' && (
        <TextField
          label="Password"
          type="password"
          autoComplete="new-password"
          hint={PASSWORD_HINT}
          value={password}
          onValue={setPassword}
        />
      )}
      {sent === '' && (
        <>
          <TextField
            label="The code from your home"
            autoComplete="off"
            className="font-mono"
            hint="It works once, for ten minutes. On the home computer, run"
            value={code}
            onValue={setCode}
          />
          <Shell>sudo daedalus-access-setup</Shell>
        </>
      )}
      <GateError>{error}</GateError>
      <Button
        type="submit"
        size="lg"
        className="mt-2 w-full"
        disabled={
          busy || code === '' || username.length < 2 || (way === 'password' && password === '')
        }
      >
        {busy ? 'One moment' : way === 'passkey' ? 'Continue with a passkey' : 'Continue'}
      </Button>
      {way === 'passkey' ? (
        <>
          <p className="m-0 text-pretty text-note text-muted-foreground">
            A passkey opens your home with your finger, your face or this computer’s own password.
          </p>
          <OtherWay onClick={() => setWay('password')}>Use a password instead</OtherWay>
        </>
      ) : (
        TAKES_PASSKEYS && (
          <OtherWay onClick={() => setWay('passkey')}>Use a passkey instead</OtherWay>
        )
      )}
    </form>
  )
}
