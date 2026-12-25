import { useId, useState } from 'react'

import type { NodeSummary } from '../../../host/controller/generated'
import { post } from '../../../lib/browser-sign-in'
import { FIELD } from '../../access/frame'
import { escOut } from '../../esc'
import { HAS_SESSION, InBrowser } from '../../in-browser'
import { ERROR_NOTE, FIELD_LABEL, INSET, NOTE_SHOWN } from '../../settings/shared'
import { Button } from '../../ui/button'
import { Input } from '../../ui/input'
import { useAction } from '../../use-action'
import { spaced } from './digits'

// An owner lets a waiting computer in with their password, posted to the controller's own door
// (agent/src/service/web/access/machine.rs). What is approved is the whole key shown when the step
// opened, never whatever waits under its name by the time it is sent.

export function Approve({ p }: { p: NodeSummary }) {
  const field = useId()
  const [key, setKey] = useState<string | null>(null)
  const [password, setPassword] = useState('')
  const { run, busy, error, clear } = useAction()
  const close = () => {
    setKey(null)
    setPassword('')
    clear()
  }

  if (!HAS_SESSION)
    return (
      <InBrowser path="/computers/manage">
        Approving a computer takes your password, in a browser.
      </InBrowser>
    )
  if (key === null) {
    return (
      <div className="flex flex-col gap-2">
        <div className="flex flex-wrap gap-2">
          <Button onClick={() => setKey(p.public_key)}>Approve…</Button>
          <Button
            variant="ghost"
            disabled={busy}
            title="Ends its request. It cannot ask again for ten minutes."
            onClick={() => run(() => post('machine/refuse', { id: p.id, publicKey: p.public_key }))}
          >
            {busy ? 'Turning it away' : 'Not mine'}
          </Button>
        </div>
        {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      </div>
    )
  }
  return (
    <form
      className={INSET}
      onKeyDown={escOut(close)}
      onSubmit={(e) => {
        e.preventDefault()
        // The question stays, working, until the list is read again: then the computer is in it.
        run(() => post('machine/approve', { id: p.id, publicKey: key, password }), {
          onDone: () => setPassword(''),
        })
      }}
    >
      <p className={NOTE_SHOWN}>
        {p.pairing_code !== null
          ? `Does ${p.hostname ?? 'the computer'} show ${spaced(p.pairing_code)} now? Then approve it with your Daedalus password.`
          : 'Are both keys the ones it shows? Then approve it with your Daedalus password.'}
      </p>
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={field}>
          Your password
        </label>
        <Input
          id={field}
          type="password"
          value={password}
          autoComplete="current-password"
          autoFocus
          className="max-w-xs"
          onChange={(e) => setPassword(e.target.value)}
        />
      </div>
      <div className="flex flex-wrap gap-2">
        <Button type="submit" size="sm" disabled={busy || password === ''}>
          {busy ? 'Approving' : 'Approve'}
        </Button>
        <Button type="button" size="sm" variant="ghost" disabled={busy} onClick={close}>
          Cancel
        </Button>
      </div>
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
    </form>
  )
}
