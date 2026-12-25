import { useEffect, useState } from 'react'
import { post } from '../../lib/browser-sign-in'
import { waysIn } from '../../lib/passkey'
import { SettingRow, TextField } from '../settings/parts'
import { ERROR_NOTE } from '../settings/shared'
import { AskDialog, DialogCancel, DialogFoot } from '../settings/side-panel'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { proven, useProof } from './proof'

// A person's own password, changed with the one they have: a session left open on a shared screen
// must not be enough. Their other sessions end; this one stays.

/** The shortest password the controller takes. */
export const PASSWORD_MIN = 12
export const PASSWORD_HINT = `${PASSWORD_MIN} characters or more`

export function OwnPassword({ ownHome = false }: { ownHome?: boolean }) {
  const [open, setOpen] = useState(false)
  const [done, setDone] = useState(false)
  // Who began with a passkey has none until they set one.
  const [has, setHas] = useState(true)
  useEffect(() => {
    waysIn()
      .then((ways) => setHas(ways.password))
      .catch(() => undefined)
  }, [])
  const says = () => {
    if (done) return 'Changed. Everywhere else you were signed in, you are signed out.'
    if (!has) return 'You have none. One lets you in where a passkey does not work.'
    if (ownHome) return 'Lets you in where a passkey does not work.'
    return 'Opens Daedalus without Pocket ID.'
  }
  return (
    <>
      <SettingRow name="Password" place="settings#Password" note={says()}>
        <Button variant="outline" onClick={() => setOpen(true)}>
          {has ? 'Change it' : 'Set one'}
        </Button>
      </SettingRow>
      {open && (
        <PasswordForm
          has={has}
          onClose={() => setOpen(false)}
          onDone={() => {
            setOpen(false)
            setDone(true)
            setHas(true)
          }}
        />
      )}
    </>
  )
}

function PasswordForm({
  has,
  onClose,
  onDone,
}: {
  has: boolean
  onClose: () => void
  onDone: () => void
}) {
  const proof = useProof({ className: 'w-full' })
  const [newPassword, setNewPassword] = useState('')
  const { run, busy, error } = useAction()
  return (
    <AskDialog
      title={has ? 'Change your password' : 'Set a password'}
      detail="You stay signed in here, and nowhere else."
      onClose={onClose}
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          run(() => proven(proof, (password) => post('password', { password, newPassword })), {
            invalidate: false,
            onDone,
          })
        }}
      >
        {proof.field}
        <TextField
          label="New password"
          type="password"
          autoComplete="new-password"
          hint={PASSWORD_HINT}
          value={newPassword}
          onValue={setNewPassword}
        />
        {error !== null && (
          <p role="alert" className={ERROR_NOTE}>
            {error}
          </p>
        )}
        <DialogFoot>
          <DialogCancel />
          <Button type="submit" disabled={busy || !proof.ready || newPassword === ''}>
            {busy ? 'One moment' : has ? 'Change it' : 'Set it'}
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}
