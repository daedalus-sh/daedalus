import { useRouter } from '@tanstack/react-router'
import { useState } from 'react'
import type { RootAnswer } from '../../host/root'
import { cn } from '../../lib/cn'
import { fetchT3RestartConfirmFn } from '../../server/t3code'
import { ArmedConfirm, RESTART, RESTART_ARMED } from '../armed-confirm'
import { useNamedAction } from '../modules/named-action'
import { NOTE } from '../tokens'
import { Button } from '../ui/button'

// The restart, in two places that share one state: the button in the head, and
// under the head the step that says what it ends. A restart ends every running
// thread and every terminal, so it is armed first, and the count is read again
// as it arms: the page's own reading is up to two minutes old.
//
// The restart is T3 Code's named action (module.json `actions.restart`, wave
// 6.6.2). Only a current preview can arm the shared action control.

/** Long enough to read the count; disarms on its own after. */
const ARM_MS = 30_000

export type T3Restart = {
  armed: boolean
  running: boolean
  asking: boolean
  answer: RootAnswer | null
  /** What the confirm says: the fresh reading once it lands, the loaded one until then. */
  cost: string
  arm: () => void
  confirm: () => void
  cancel: () => void
}

export function useT3Restart(loaded: string): T3Restart {
  const router = useRouter()
  const [fresh, setFresh] = useState<string | null>(null)
  const restart = useNamedAction('t3code', 'restart', () => void router.invalidate())
  return {
    ...restart,
    cost: [restart.preview?.confirm, fresh ?? loaded].filter(Boolean).join(' '),
    arm: () => {
      setFresh(null)
      restart.arm()
      void fetchT3RestartConfirmFn().then(setFresh, () => undefined)
    },
  }
}

/** The head's control. `pending`: a newer build is installed, and this is what applies it. */
export function RestartButton({ r, pending }: { r: T3Restart; pending: boolean }) {
  return (
    <Button
      type="button"
      variant={pending ? 'default' : 'outline'}
      disabled={r.asking || r.running || r.armed}
      onClick={r.arm}
    >
      {r.running ? 'Restarting' : 'Restart'}
    </Button>
  )
}

/** Under the head: the cost and the confirm while armed, and a restart that did not happen. */
export function RestartStep({ r }: { r: T3Restart }) {
  if (r.armed) {
    return (
      <ArmedConfirm
        ms={ARM_MS}
        className={cn(RESTART, RESTART_ARMED, 'mb-6')}
        cost={r.cost}
        confirm="Restart now"
        onConfirm={r.confirm}
        onCancel={r.cancel}
      />
    )
  }
  if (r.answer === null) return null
  if (r.answer.outcome === 'done')
    return (
      <p role="status" className={cn(NOTE, 'm-0 mb-6 text-foreground')}>
        It restarted.
      </p>
    )
  return (
    <p role="alert" className={cn(NOTE, 'm-0 mb-6 text-danger-ink')}>
      {r.answer.detail === '' ? 'It did not restart.' : r.answer.detail}
    </p>
  )
}
