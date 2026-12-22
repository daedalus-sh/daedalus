import { useCallback, useEffect, useId, useState } from 'react'
import { post, type Recovery, recovery, recoveryKeyOf } from '../../lib/browser-sign-in'
import { Until } from '../ago'
import { ERROR_NOTE, FIELD_LABEL, NOTE_SHOWN } from '../settings/shared'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { useAction } from '../use-action'
import { FIELD } from './frame'
import { ShownOnce } from './shown-once'

// An owner's recovery on the controller's own sign-in (wave 6.4.4): whether
// they hold a recovery key, a new one (which ends the old), the key revoked,
// and a console code still outstanding cancelled. Making or revoking a key
// asks for the password again: a session left open on a shared screen must
// not be enough to take the way back in.

const SECTION_TITLE = 'm-0 text-[0.875rem] [font-weight:560]'

const when = (at: number) =>
  new Date(at * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })

export function RecoveryPanel() {
  const ids = { pass: useId() }
  const [state, setState] = useState<Recovery | string>()
  const [password, setPassword] = useState('')
  const [shown, setShown] = useState<string | null>(null)
  const { run, busy, error, notice } = useAction()

  const load = useCallback(() => {
    recovery()
      .then((v) => setState('ok' in v ? v.reason : v))
      .catch(() => setState('The controller did not answer.'))
  }, [])
  useEffect(load, [load])

  const act = (path: string, said: string, body: Record<string, string> = {}) =>
    run(() => post(path, body), {
      invalidate: false,
      notice: said,
      onDone: (v) => {
        setPassword('')
        setShown(recoveryKeyOf(v))
        load()
      },
    })

  if (shown !== null) {
    return (
      <section className="flex flex-col gap-3 border-hairline border-t pt-5">
        <h2 className={SECTION_TITLE}>Recovery</h2>
        <ShownOnce value={shown} done="Done" onDone={() => setShown(null)} />
      </section>
    )
  }

  return (
    <section className="flex flex-col gap-3 border-hairline border-t pt-5">
      <h2 className={SECTION_TITLE}>Recovery</h2>
      {state === undefined ? (
        <p className={NOTE_SHOWN}>Reading…</p>
      ) : typeof state === 'string' ? (
        <p className={ERROR_NOTE}>{state}</p>
      ) : (
        <>
          <p className={NOTE_SHOWN}>
            {state.keyMadeAt === null
              ? 'You hold no recovery key. Without one, losing every signed-in device leaves only the console code on the box.'
              : `Your recovery key was made ${when(state.keyMadeAt)}. It works once, in any browser, at /access/recover.`}
          </p>
          <div className={FIELD}>
            <label className={FIELD_LABEL} htmlFor={ids.pass}>
              Your password, to make or revoke a key
            </label>
            <Input
              id={ids.pass}
              type="password"
              value={password}
              autoComplete="current-password"
              onChange={(e) => setPassword(e.target.value)}
            />
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              disabled={busy || password === ''}
              onClick={() =>
                act('recovery/rotate', 'A new key is made; the old one no longer works.', {
                  password,
                })
              }
            >
              {state.keyMadeAt === null ? 'Make a recovery key' : 'Make a new key'}
            </Button>
            {state.keyMadeAt !== null && (
              <Button
                size="sm"
                variant="outline"
                disabled={busy || password === ''}
                onClick={() =>
                  act('recovery/revoke', 'Your recovery key no longer works.', { password })
                }
              >
                Revoke the key
              </Button>
            )}
          </div>
          {state.consoleUntil !== null && (
            <div className="flex items-center justify-between gap-3">
              <p className={NOTE_SHOWN}>
                A console code is outstanding for <Until at={state.consoleUntil * 1000} />.
              </p>
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() => act('recovery/console-cancel', 'The console code no longer works.')}
              >
                Cancel it
              </Button>
            </div>
          )}
        </>
      )}
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      {notice !== null && <p className={NOTE_SHOWN}>{notice}</p>}
    </section>
  )
}
