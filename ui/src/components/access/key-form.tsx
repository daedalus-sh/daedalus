import { useState } from 'react'
import { post, recoveryKeyOf } from '../../lib/browser-sign-in'
import { TextField } from '../settings/parts'
import { ERROR_NOTE } from '../settings/shared'
import { AskDialog, DialogCancel, DialogFoot } from '../settings/side-panel'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { ShownOnce } from './shown-once'

// Everything an owner does with their recovery key. Each asks for the password again: a session
// left open on a shared screen must not be enough.

export type Ask = 'make' | 'replace' | 'revoke' | 'use' | 'hold'

const ASKS: Record<
  Ask,
  { path: string; title: string; detail: string; go: string; going: string; typed: boolean }
> = {
  make: {
    path: 'recovery/rotate',
    title: 'Make a recovery key',
    detail: 'It is shown once, for your password manager.',
    go: 'Make it',
    going: 'Making it',
    typed: false,
  },
  replace: {
    path: 'recovery/rotate',
    title: 'Make a new recovery key',
    detail: 'The one you have no longer lets you in. The new one is shown once.',
    go: 'Make it',
    going: 'Making it',
    typed: false,
  },
  revoke: {
    path: 'recovery/revoke',
    title: 'Revoke your recovery key?',
    detail:
      'If you lose every phone and computer, there is no way back in from outside until you make another.',
    go: 'Revoke',
    going: 'Revoking it',
    typed: false,
  },
  use: {
    path: 'recovery/use',
    title: 'Use the key you have',
    detail: 'Your computers learn to know it. The key itself is not kept.',
    go: 'Use it',
    going: 'Telling them',
    typed: true,
  },
  hold: {
    path: 'recovery/hold',
    title: 'Keep the settings here again',
    detail: 'Every computer listens to this one from then on.',
    go: 'Keep them here',
    going: 'Telling them',
    typed: true,
  },
}

/** Asks, and shows a new key the one time it is told. */
export function KeyDialog({
  ask,
  onClose,
  onDone,
}: {
  ask: Ask
  onClose: () => void
  /** It is done, though a new key may still be on the screen. */
  onDone: () => void
}) {
  const [shown, setShown] = useState<string | null>(null)
  const [key, setKey] = useState('')
  const [password, setPassword] = useState('')
  const { run, busy, error } = useAction()
  const a = ASKS[ask]
  if (shown !== null)
    return (
      <AskDialog title="Your recovery key" stays onClose={onClose}>
        <ShownOnce value={shown} done="Done" onDone={onClose} />
      </AskDialog>
    )
  return (
    <AskDialog title={a.title} detail={a.detail} onClose={onClose}>
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          run(() => post(a.path, a.typed ? { password, key } : { password }), {
            invalidate: false,
            onDone: (v) => {
              const next = recoveryKeyOf(v)
              setPassword('')
              setKey('')
              onDone()
              if (next === null) onClose()
              else setShown(next)
            },
          })
        }}
      >
        {a.typed && (
          <TextField
            label="Recovery key"
            autoComplete="off"
            className="font-mono"
            value={key}
            onValue={setKey}
          />
        )}
        <TextField
          label="Your password"
          type="password"
          autoComplete="current-password"
          value={password}
          onValue={setPassword}
        />
        {error !== null && (
          <p role="alert" className={ERROR_NOTE}>
            {error}
          </p>
        )}
        <DialogFoot>
          <DialogCancel />
          <Button
            type="submit"
            variant={ask === 'revoke' ? 'destructive' : 'default'}
            disabled={busy || password === '' || (a.typed && key === '')}
          >
            {busy ? a.going : a.go}
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}
