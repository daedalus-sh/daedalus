import { useId, useState } from 'react'
import { post } from '../../lib/browser-sign-in'
import { ERROR_NOTE, FIELD_LABEL, NOTE_SHOWN } from '../settings/shared'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { useAction } from '../use-action'
import { FIELD } from './frame'

// A signed-in person's own password, changed with the one they have: a
// session left open on a shared screen must not be enough. Their other
// sessions end; this one stays.

export function OwnPassword() {
  const ids = { now: useId(), next: useId() }
  const [password, setPassword] = useState('')
  const [newPassword, setNewPassword] = useState('')
  const { run, busy, error, notice } = useAction()

  return (
    <form
      className="flex flex-col gap-3 border-hairline border-t pt-5"
      onSubmit={(e) => {
        e.preventDefault()
        run(() => post('password', { password, newPassword }), {
          invalidate: false,
          notice: 'Your password is changed. Your other sessions have ended.',
          onDone: () => {
            setPassword('')
            setNewPassword('')
          },
        })
      }}
    >
      <h2 className="m-0 text-[0.875rem] [font-weight:560]">Password</h2>
      <div className="grid gap-3 sm:grid-cols-2">
        <div className={FIELD}>
          <label className={FIELD_LABEL} htmlFor={ids.now}>
            Your password
          </label>
          <Input
            id={ids.now}
            type="password"
            value={password}
            autoComplete="current-password"
            onChange={(e) => setPassword(e.target.value)}
          />
        </div>
        <div className={FIELD}>
          <label className={FIELD_LABEL} htmlFor={ids.next}>
            New password (12 or more)
          </label>
          <Input
            id={ids.next}
            type="password"
            value={newPassword}
            autoComplete="new-password"
            onChange={(e) => setNewPassword(e.target.value)}
          />
        </div>
      </div>
      <Button
        type="submit"
        variant="outline"
        className="self-start"
        disabled={busy || password === '' || newPassword === ''}
      >
        Change it
      </Button>
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      {notice !== null && <p className={NOTE_SHOWN}>{notice}</p>}
    </form>
  )
}
