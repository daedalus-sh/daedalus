import { useState } from 'react'
import type { RootAnswer } from '../../host/root'
import { cn } from '../../lib/cn'
import type { ActionPreview } from '../../lib/operation-types'
import { errorText } from '../../lib/redact'
import { previewModuleAction, runModuleAction } from '../../server/modules'
import { ArmedConfirm, RESTART, RESTART_ARMED } from '../armed-confirm'
import { useRootAction } from '../root-action'
import { NOTE } from '../tokens'
import { Button } from '../ui/button'
import { useArmed } from '../use-armed'

// A module's named action (Daedalus 1.0, wave 6.6.2): one fixed root verb
// its manifest names, run in two steps that cannot drift apart.
//
// Arming asks the controller what the click would do (`previewModuleAction`):
// the label and what it ends, as the host declares them now, and a binding.
// The click sends the binding back, and the controller refuses it if the
// target or the policy changed in between (agent/src/service/web/
// module_page.rs). Nothing here names a verb or a unit: the page only knows
// the action's name.

/** Long enough to read what it ends; disarms on its own after. */
const ARM_MS = 30_000

export type NamedAction = {
  armed: boolean
  running: boolean
  /** Reading what the press would do, before it is asked. */
  asking: boolean
  /** What the armed click would do, as the controller stated it. */
  preview: ActionPreview | null
  answer: RootAnswer | null
  arm: () => void
  confirm: () => void
  cancel: () => void
}

export function useNamedAction(
  module: string,
  action: string,
  onSettle?: (a: RootAnswer) => void,
): NamedAction {
  const [armed, arm, disarm] = useArmed(ARM_MS)
  const [preview, setPreview] = useState<ActionPreview | null>(null)
  const [asking, setAsking] = useState(false)
  const [refusal, setRefusal] = useState<RootAnswer | null>(null)
  const { running, answer, start } = useRootAction(onSettle === undefined ? {} : { onSettle })
  return {
    armed: armed && preview !== null,
    running,
    asking,
    preview,
    answer: refusal ?? answer,
    arm: () => {
      setPreview(null)
      setAsking(true)
      setRefusal(null)
      void previewModuleAction({ data: { module, action } }).then(
        (p) => {
          setAsking(false)
          if (p === null) {
            setRefusal({
              outcome: 'refused',
              detail: 'This cannot be done now.',
            })
            return
          }
          setPreview(p)
          arm()
        },
        (e: unknown) => {
          setAsking(false)
          setRefusal({ outcome: 'failed', detail: errorText(e) })
        },
      )
    },
    confirm: () => {
      disarm()
      if (preview === null) return
      const { binding } = preview
      start(() => runModuleAction({ data: { module, action, binding } }))
    },
    cancel: disarm,
  }
}

/** One action: its button, then while armed what it ends and the confirm. */
export function NamedActionControl({
  module,
  action,
  label,
}: {
  module: string
  action: string
  label: string
}) {
  const a = useNamedAction(module, action)
  return (
    <div className="flex flex-col items-start gap-2">
      <Button
        type="button"
        size="sm"
        variant="outline"
        disabled={a.asking || a.running || a.armed}
        onClick={a.arm}
      >
        {a.running ? `${label}…` : label}
      </Button>
      {a.armed && a.preview !== null ? (
        <ArmedConfirm
          ms={ARM_MS}
          className={cn(RESTART, RESTART_ARMED)}
          cost={a.preview.confirm}
          confirm={`${a.preview.label} now`}
          onConfirm={a.confirm}
          onCancel={a.cancel}
        />
      ) : a.answer !== null && a.answer.outcome !== 'done' ? (
        <p className={cn(NOTE, 'm-0 text-danger-ink')}>
          {a.answer.detail === '' ? `${label}: it did not work.` : a.answer.detail}
        </p>
      ) : a.answer?.outcome === 'done' ? (
        <p role="status" className={cn(NOTE, 'm-0')}>{`${label}: it worked.`}</p>
      ) : null}
    </div>
  )
}
