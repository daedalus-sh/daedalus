import { useCallback, useEffect, useState } from 'react'
import { post, type Recovery, recovery, recoveryKeyOf } from '../../lib/browser-sign-in'
import { DAY, LocalTime, Until } from '../ago'
import { SettingRow, TextField } from '../settings/parts'
import { ERROR_NOTE } from '../settings/shared'
import { AskDialog, DialogCancel, DialogFoot } from '../settings/side-panel'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { ShownOnce } from './shown-once'

// An owner's way back in: whether they hold a recovery key, a new one (which ends the old), the key
// revoked, and a code still out on the server's screen cancelled. Making or revoking a key asks for
// the password again: a session left open on a shared screen must not be enough to take it.

type Ask = 'make' | 'revoke'

export function RecoveryRows() {
  const [state, setState] = useState<Recovery | string>()
  const [ask, setAsk] = useState<Ask | null>(null)
  const [shown, setShown] = useState<string | null>(null)
  const { run, busy, error } = useAction()

  const load = useCallback(
    () =>
      recovery()
        .then((v) => setState('ok' in v ? v.reason : v))
        .catch(() => setState('Your home did not answer.')),
    [],
  )
  useEffect(() => void load(), [load])

  const known = typeof state === 'object' ? state : null
  const has = known !== null && known.keyMadeAt !== null
  return (
    <>
      <SettingRow
        name="Recovery key"
        wide
        place="settings#Recovery key"
        note={
          known === null ? (
            typeof state === 'string' ? (
              <span className="text-danger-ink">{state}</span>
            ) : (
              'One moment'
            )
          ) : known.keyMadeAt === null ? (
            'You have none. If you lose every phone and computer, only a code on the home computer itself lets you back in.'
          ) : (
            <>
              Made on <LocalTime at={known.keyMadeAt * 1000} opts={DAY} />. It lets you back in
              once, after you lose every phone and computer.
            </>
          )
        }
      >
        {has && (
          <Button variant="destructive" onClick={() => setAsk('revoke')}>
            Revoke
          </Button>
        )}
        <Button variant="outline" disabled={known === null} onClick={() => setAsk('make')}>
          {has ? 'Make a new one' : 'Make one'}
        </Button>
      </SettingRow>
      {known !== null && known.consoleUntil !== null && (
        <SettingRow
          name="A code is out"
          note={
            <>
              Somebody asked your home for a way back in. It works for{' '}
              <Until at={known.consoleUntil * 1000} />.
              {error !== null && <span className="block text-danger-ink">{error}</span>}
            </>
          }
        >
          <Button
            variant="destructive"
            disabled={busy}
            onClick={() =>
              run(() => post('recovery/console-cancel'), { invalidate: false, onDone: load })
            }
          >
            {busy ? 'Cancelling it' : 'Cancel it'}
          </Button>
        </SettingRow>
      )}
      {ask !== null && (
        <KeyForm
          ask={ask}
          has={has}
          onClose={() => setAsk(null)}
          onDone={async (key) => {
            await load()
            setAsk(null)
            setShown(key)
          }}
        />
      )}
      {shown !== null && (
        <AskDialog title="Your recovery key" stays onClose={() => setShown(null)}>
          <ShownOnce value={shown} done="Done" onDone={() => setShown(null)} />
        </AskDialog>
      )}
    </>
  )
}

function KeyForm({
  ask,
  has,
  onClose,
  onDone,
}: {
  ask: Ask
  has: boolean
  onClose: () => void
  onDone: (key: string | null) => Promise<void>
}) {
  const [password, setPassword] = useState('')
  const { run, busy, error } = useAction()
  const make = ask === 'make'
  return (
    <AskDialog
      title={make ? 'Make a recovery key' : 'Revoke your recovery key?'}
      detail={
        make
          ? has
            ? 'The one you have stops working.'
            : 'It is shown once, for your password manager.'
          : 'If you lose every phone and computer, there is no way back in from outside until you make another.'
      }
      onClose={onClose}
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          run(() => post(make ? 'recovery/rotate' : 'recovery/revoke', { password }), {
            invalidate: false,
            onDone: (v) => onDone(recoveryKeyOf(v)),
          })
        }}
      >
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
            variant={make ? 'default' : 'destructive'}
            disabled={busy || password === ''}
          >
            {make ? (busy ? 'Making it' : 'Make it') : busy ? 'Revoking it' : 'Revoke'}
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}
