import { useEffect, useId, useRef } from 'react'
import { called } from '../../lib/agent/updates'
import { cn } from '../../lib/cn'
import type { NodeRow } from '../../lib/repo/nodes'
import { grantSantreeFn } from '../../server/nodes'
import { useEsc } from '../esc'
import { ERROR_NOTE, INSET, NOTE_SHOWN } from '../settings/shared'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Lines } from './kit'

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
  const box = useRef<HTMLElement>(null)
  const { run, busy, error } = useAction()
  useEsc(!busy, onClose)

  // Opened from a link: brought into view.
  useEffect(() => {
    box.current?.scrollIntoView({ block: 'center' })
  }, [])

  const confirm = () => {
    if (busy) return
    // Once the page has read it, the switch over this is on and this is gone (./policy.ts).
    run(() => grantSantreeFn({ data: { id: n.id, fingerprint: n.fingerprint } }))
  }

  return (
    <section ref={box} aria-labelledby={titleId} className={cn(INSET, 'mt-3')}>
      <h4 id={titleId} className="m-0 text-ui font-semibold">
        Turn on Santree for {n.name}
      </h4>
      <Lines
        rows={[
          { k: 'Computer', v: n.name },
          { k: 'System', v: `${os}, Daedalus ${called(agentVersion)}` },
          { k: 'Its key', code: n.fingerprint },
          { k: 'Its id', code: n.id },
        ]}
      />
      <p className={NOTE_SHOWN}>
        Santree there can then open terminals and run commands on the home computer, as its
        operator, who has root. Confirm only if you just asked for this from that computer.
      </p>
      <div className="flex flex-col gap-2">
        {error !== null && <p className={ERROR_NOTE}>{error}</p>}
        <div className="flex flex-wrap gap-2">
          <Button type="button" size="sm" disabled={busy} onClick={confirm}>
            {busy ? 'Turning it on' : 'Turn on Santree'}
          </Button>
          <Button type="button" size="sm" variant="ghost" disabled={busy} onClick={onClose}>
            Cancel
          </Button>
        </div>
      </div>
    </section>
  )
}
