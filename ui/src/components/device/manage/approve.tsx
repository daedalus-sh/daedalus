import { useState } from 'react'

import type { NodeSummary } from '../../../host/controller/generated'
import { post } from '../../../lib/browser-sign-in'
import { proven, useProof } from '../../access/proof'
import { escOut } from '../../esc'
import { HAS_SESSION, InBrowser } from '../../in-browser'
import { ERROR_NOTE, INSET, NOTE_SHOWN } from '../../settings/shared'
import { Button } from '../../ui/button'
import { useAction } from '../../use-action'
import { spaced } from './digits'

// An owner lets a waiting computer in with their password, posted to the controller's own door
// (agent/src/service/web/access/machine.rs). What is approved is the whole key shown when the step
// opened, never whatever waits under its name by the time it is sent.

export function Approve({ p }: { p: NodeSummary }) {
  const [key, setKey] = useState<string | null>(null)
  const proof = useProof({ autoFocus: true, className: 'max-w-xs' })
  const { run, busy, error, clear } = useAction()
  const close = () => {
    setKey(null)
    clear()
  }

  if (!HAS_SESSION)
    return <InBrowser path="/computers/manage">A computer is approved in a browser.</InBrowser>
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
        run(() =>
          proven(proof, (password) =>
            post('machine/approve', { id: p.id, publicKey: key, password }),
          ),
        )
      }}
    >
      <p className={NOTE_SHOWN}>
        {p.pairing_code !== null
          ? `Does ${p.hostname ?? 'the computer'} show ${spaced(p.pairing_code)} now? Then approve it.`
          : 'Are both keys the ones it shows? Then approve it.'}
      </p>
      {proof.field}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" size="sm" disabled={busy || !proof.ready}>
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
