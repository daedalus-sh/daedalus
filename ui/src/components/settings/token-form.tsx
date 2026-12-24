import { type ReactNode, useState } from 'react'
import type { TokenCheck } from '../../core/settings/types'
import type { Result } from '../../lib/result'
import { LocalTime } from '../ago'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { TextField } from './parts'
import { ERROR_NOTE } from './shared'
import { AskDialog, DialogCancel, DialogFoot } from './side-panel'

/** When a token ends, or what its issuer says is wrong with it, as rows of its panel. */
export function tokenEnd(configured: boolean, check: TokenCheck | undefined) {
  if (!configured || check === undefined) return []
  if (!check.ok) return [{ k: 'It says', v: check.reason ?? 'Refused' }]
  return [
    {
      k: 'Ends',
      v:
        check.value.expiresOn === null ? (
          'Never'
        ) : (
          <LocalTime
            at={check.value.expiresOn}
            opts={{ month: 'short', day: 'numeric', year: 'numeric' }}
          />
        ),
    },
  ]
}

/**
 * A key pasted in, tried by the server and sealed in the vault. The value lives here only while it is
 * typed: a refused one stays, to be corrected, and one that is taken in is cleared. It never comes back: the server answers with what it
 * checked, not with what it was given.
 */
export function TokenButton<V>({
  opener,
  title,
  label,
  main = false,
  shapeError,
  apply,
  said,
  children,
}: {
  opener: string
  title: string
  label: string
  /** The panel's one black button: there is no key yet. */
  main?: boolean
  shapeError: (v: string) => string | null
  apply: (token: string) => Promise<Result<V>>
  /** What the dialog says once it is applying, from what the server checked. */
  said: (checked: V) => string
  /** What happens to it once sent. */
  children: ReactNode
}) {
  const [open, setOpen] = useState(false)
  const [token, setToken] = useState('')
  const { run, busy, error, notice, clear } = useAction()
  const local = token === '' ? null : shapeError(token)
  const wrong = local ?? error
  const close = () => {
    setOpen(false)
    setToken('')
    clear()
  }
  return (
    <>
      <Button variant={main ? 'default' : 'outline'} onClick={() => setOpen(true)}>
        {opener}
      </Button>
      {open && (
        <AskDialog
          title={notice === null ? title : 'Taken in'}
          detail={notice ?? children}
          onClose={close}
        >
          {notice !== null ? (
            <DialogFoot>
              <Button onClick={close}>Close</Button>
            </DialogFoot>
          ) : (
            <form
              className="flex flex-col gap-4"
              onSubmit={(e) => {
                e.preventDefault()
                if (busy || token === '' || local !== null) return
                run(() => apply(token), {
                  onDone: () => setToken(''),
                  notice: (r) => said(r.value),
                })
              }}
            >
              <TextField
                label={label}
                type="password"
                autoComplete="off"
                autoFocus
                value={token}
                onValue={(v) => {
                  setToken(v)
                  clear()
                }}
                aria-invalid={local !== null}
              />
              {wrong !== null && (
                <p role="alert" className={ERROR_NOTE}>
                  {wrong}
                </p>
              )}
              <DialogFoot>
                <DialogCancel />
                <Button type="submit" disabled={busy || token === '' || local !== null}>
                  {busy ? 'Trying it…' : 'Try and apply'}
                </Button>
              </DialogFoot>
            </form>
          )}
        </AskDialog>
      )}
    </>
  )
}
