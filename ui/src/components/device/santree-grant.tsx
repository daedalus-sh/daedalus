import { useEffect, useId, useRef } from 'react'
import type { NodeRow } from '../../lib/repo/nodes'
import { grantSantreeFn } from '../../server/nodes'
import { ERROR_NOTE, INSET, Mono, NOTE_SHOWN, Rows } from '../settings/shared'
import { Button } from '../ui/button'
import { useAction } from '../use-action'

// The one way santree is turned on for a computer: from its settings, or from the computer and from
// santree itself, which open this page at `?tab=settings&santree=on` (agent settings.rs
// `confirm_url`). It is a shell on the server as its operator, who has root through sudo, so it names
// the computer and shows its full key, and lib/repo/nodes.ts `grantSantree` checks the key shown here
// against the row. Not a form, so a click before the page is ready does nothing.

export function SantreeGrant({
  n,
  os,
  agentVersion,
  onClose,
}: {
  n: NodeRow
  os: string
  agentVersion: string
  onClose: () => void
}) {
  const titleId = useId()
  const box = useRef<HTMLDivElement>(null)
  const { run, busy, error, notice: done } = useAction()

  // Opened from a link: brought into view.
  useEffect(() => {
    box.current?.scrollIntoView({ block: 'center' })
  }, [])

  const confirm = () => {
    if (busy) return
    run(() => grantSantreeFn({ data: { id: n.id, fingerprint: n.fingerprint } }), {
      notice: (r) =>
        r.already
          ? `Santree was already on for ${n.name}.`
          : `Santree is on for ${n.name}. It shows there within seconds.`,
    })
  }

  return (
    <div ref={box} role="dialog" aria-labelledby={titleId} className={INSET}>
      <h4 id={titleId} className="m-0 text-ui font-semibold">
        Turn on Santree for {n.name}
      </h4>
      <Rows
        rows={[
          { k: 'Computer', v: <span>{n.name}</span> },
          { k: 'System', v: <span>{`${os}, Daedalus ${agentVersion}`}</span> },
          { k: 'Its key', v: <Mono>{n.fingerprint}</Mono> },
          { k: 'Its number', v: <Mono>{n.id}</Mono> },
        ]}
      />
      <p className={NOTE_SHOWN}>
        Santree there can then open terminals and run commands on the server, as its operator, who
        has root. Confirm only if you just asked for this from that computer.
      </p>
      {done !== null ? (
        <div className="flex flex-col gap-2">
          <p className={NOTE_SHOWN}>{done}</p>
          <div>
            <Button size="sm" variant="outline" onClick={onClose}>
              Close
            </Button>
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-2">
          {error !== null && <p className={ERROR_NOTE}>{error}</p>}
          <div className="flex flex-wrap gap-2">
            <Button type="button" size="sm" disabled={busy} onClick={confirm}>
              Turn on Santree
            </Button>
            <Button type="button" size="sm" variant="ghost" disabled={busy} onClick={onClose}>
              Cancel
            </Button>
          </div>
        </div>
      )}
    </div>
  )
}
