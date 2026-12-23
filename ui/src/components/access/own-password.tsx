import { useState } from 'react'
import { post } from '../../lib/browser-sign-in'
import { SettingRow, TextField } from '../settings/parts'
import { ERROR_NOTE } from '../settings/shared'
import { AskDialog, DialogFoot } from '../settings/side-panel'
import { Button } from '../ui/button'
import { useAction } from '../use-action'

// A person's own password, changed with the one they have: a session left open on a shared screen
// must not be enough. Their other sessions end; this one stays.

/** The shortest password the controller takes. */
export const PASSWORD_MIN = 12
export const PASSWORD_HINT = `${PASSWORD_MIN} characters or more`

export function OwnPassword() {
  const [open, setOpen] = useState(false)
  const [done, setDone] = useState(false)
  return (
    <>
      <SettingRow
        name="Password"
        place="settings#Password"
        note={
          done
            ? 'Changed. Everywhere else you were signed in, you are signed out.'
            : 'Opens Daedalus without Pocket ID'
        }
      >
        <Button variant="outline" onClick={() => setOpen(true)}>
          Change it
        </Button>
      </SettingRow>
      {open && (
        <PasswordForm
          onClose={() => setOpen(false)}
          onDone={() => {
            setOpen(false)
            setDone(true)
          }}
        />
      )}
    </>
  )
}

function PasswordForm({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const [password, setPassword] = useState('')
  const [newPassword, setNewPassword] = useState('')
  const { run, busy, error } = useAction()
  return (
    <AskDialog
      title="Change your password"
      detail="You stay signed in here, and nowhere else."
      onClose={onClose}
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          run(() => post('password', { password, newPassword }), { invalidate: false, onDone })
        }}
      >
        <TextField
          label="Password now"
          type="password"
          autoComplete="current-password"
          value={password}
          onValue={setPassword}
        />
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
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={busy || password === '' || newPassword === ''}>
            Change it
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}
