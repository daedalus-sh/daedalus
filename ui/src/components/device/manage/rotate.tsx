import { useState } from 'react'

import type { RotationInfo } from '../../../host/controller/generated'
import { ROTATION_GRACE, ROTATION_GRACES, type RotationGrace } from '../../../lib/agent/policy'
import { cn } from '../../../lib/cn'
import { rotateControllerKeyFn } from '../../../server/nodes'
import { Until } from '../../ago'
import { ArmedConfirm } from '../../armed-confirm'
import { useNow } from '../../poll'
import { ASIDE, CONTROL_H, ERROR_NOTE, INSET, Line, Mono, NOTE_SHOWN } from '../../settings/shared'
import { Button } from '../../ui/button'
import { Picker } from '../../ui/picker'
import { useAction } from '../../use-action'
import { useArmed, useOpener } from '../../use-armed'

// The server's key, handed on (`controller.rotate`). Armed first: a computer with a Daedalus of
// before the list of who belongs is locked out once the old key ends, which is said before the click.

/** Long enough to pick a grace and read the cost; disarms on its own after. */
const ARM_MS = 60_000

const GRACE_OPTIONS = ROTATION_GRACES.map((g) => ({ value: g, label: ROTATION_GRACE[g].label }))

/** The rotation under way, as one row value: from which key, when it retires, who still uses it. */
export function RotationState({ r }: { r: RotationInfo }) {
  const now = useNow(false)
  const left = now === null ? null : (Date.parse(r.retires_at) - now) / 1000
  const old = r.old_key_connections
  return (
    <span className="inline-flex flex-col items-start gap-1">
      <Line>
        <span>
          From <Mono>{r.from_fingerprint}</Mono>
        </span>
        <span className={ASIDE}>
          the old one ends{' '}
          {left === null || left > 0 ? (
            <>
              in <Until at={r.retires_at} />
            </>
          ) : (
            'at the next start'
          )}{' '}
          ({r.retires_at.slice(0, 16).replace('T', ' ')} UTC)
        </span>
      </Line>
      <span className={cn(ASIDE, old > 0 && 'text-warning-ink')}>
        {old === 0
          ? 'Nobody uses the old one'
          : `${String(old)} still use${old === 1 ? 's' : ''} the old one`}
      </span>
    </span>
  )
}

/** The button, and the step that says what happens before anything does. */
export function RotateKey({ rotating }: { rotating: boolean }) {
  const [armed, arm, disarm] = useArmed(ARM_MS)
  const [grace, setGrace] = useState<RotationGrace>('7d')
  const { run, busy, error } = useAction()
  const button = useOpener(armed || busy)

  if (rotating) {
    return (
      <p className={NOTE_SHOWN}>
        It is changing now. It can change again once the old one has ended.
      </p>
    )
  }

  if (!armed) {
    return (
      <div className="flex flex-col gap-2">
        <div>
          <Button ref={button} size="sm" variant="outline" disabled={busy} onClick={arm}>
            {busy ? 'Changing it' : 'Change its key…'}
          </Button>
        </div>
        {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      </div>
    )
  }

  return (
    <ArmedConfirm
      ms={ARM_MS}
      className={cn(INSET, 'basis-full')}
      costClassName={NOTE_SHOWN}
      noteClassName={ASIDE}
      cost="Your home makes a new key and answers to both for a while. Each computer takes the new one by itself, also one that comes back later. One without the newest Daedalus has to come back in that time, or join again."
      confirm="Change it now"
      disabled={busy}
      onConfirm={() => {
        disarm()
        run(() => rotateControllerKeyFn({ data: { grace } }))
      }}
      onCancel={disarm}
    >
      <Line>
        <span className={ASIDE}>Answer to both for</span>
        <Picker
          value={grace}
          onChange={(v) => setGrace(v as RotationGrace)}
          options={GRACE_OPTIONS}
          className={cn(CONTROL_H, 'w-32')}
        />
      </Line>
    </ArmedConfirm>
  )
}
