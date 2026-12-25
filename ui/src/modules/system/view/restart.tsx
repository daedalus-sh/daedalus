import { useRef, useState } from 'react'
import {
  ARM_MS,
  ArmedConfirm,
  RESTART_NOTE,
  RESTART_STATE,
} from '../../../components/armed-confirm'
import { usePoll } from '../../../components/poll'
import { Button } from '../../../components/ui/button'
import { useArmed, useOpener } from '../../../components/use-armed'
import { client } from '../../../lib/client'
import { cn } from '../../../lib/cn'
import { duration, num } from '../../../lib/format'
import { errorText } from '../../../lib/redact'
import { requestRebootFn } from '../../../server/host'

/* The restart control, under the case photo. Quiet at rest and deliberately
   not primary: it is one ghost button with no colour of its own, because a
   control that looks important gets clicked to find out what it does. */
const HEALTH_MS = 3_000
/** Its section already says what it costs: no line of its own above it. */
const PLAIN = 'flex flex-col items-start gap-2.5'

type RestartPhase = 'idle' | 'dispatching' | 'refused' | 'unconfirmed' | 'down' | 'back'

/**
 * Restart the server.
 *
 * Confirm once. A lost reply leaves the restart unresolved, so hide the
 * button and watch for the service to disappear and return. Reachability
 * alone cannot prove that the kernel restarted.
 */
export function RestartControl({
  containers,
  uptimeSeconds,
}: {
  containers: number | null
  uptimeSeconds: number | null
}) {
  const [phase, setPhase] = useState<RestartPhase>('idle')
  const [armed, arm, disarm] = useArmed(ARM_MS)
  const [refusal, setRefusal] = useState('')
  const opener = useOpener(armed)
  // "Back" only means something after a "gone": the first health poll is
  // answered by a container that has not been told to stop yet, and without
  // this the restart would report itself finished before it had begun.
  // The ref is what the poll decides on — the effect closes over it once — and
  // the state beside it is what the copy reads.
  const gone = useRef(false)
  const [sawDown, setSawDown] = useState(false)

  // Nothing will report the restart finished, so this phase asks the box
  // instead. /api/healthz is the one unauthenticated path (it is the
  // forward-auth bypass gatus uses), which is what makes it answerable the
  // moment the app is serving again.
  usePoll(
    async () => {
      if (!(await client.reachable())) {
        gone.current = true
        setSawDown(true)
        return
      }
      if (gone.current) setPhase('back')
    },
    HEALTH_MS,
    phase === 'down' || phase === 'unconfirmed',
    { own: true },
  )

  if (armed && phase !== 'dispatching' && phase !== 'down') {
    return (
      <ArmedConfirm
        className="flex flex-col items-start gap-3"
        cost={
          <>
            Everything on the home computer stops for a couple of minutes.{' '}
            <strong className="font-medium text-warning-ink">
              Names stop working in the whole house
            </strong>
            : Pi-hole runs here, so no phone or computer finds an address until it is back.{' '}
            {containers === null ? 'Every container' : `All ${num(containers)} containers`} stop and
            start again, and {duration(uptimeSeconds)} of uptime goes back to zero.
          </>
        }
        confirm="Restart your home"
        onConfirm={() => {
          disarm()
          setRefusal('')
          gone.current = false
          setSawDown(false)
          setPhase('dispatching')
          void requestRebootFn()
            .then((r) => {
              if (r.state === 'unconfirmed') {
                setPhase('unconfirmed')
              } else if (r.state === 'rebooting') {
                setPhase('down')
              } else {
                setRefusal(r.reason)
                setPhase('refused')
              }
            })
            .catch((e: unknown) => {
              if (e instanceof TypeError) {
                setPhase('unconfirmed')
                return
              }
              setRefusal(errorText(e))
              setPhase('refused')
            })
        }}
        onCancel={disarm}
      />
    )
  }

  if (phase === 'dispatching' || phase === 'down' || phase === 'unconfirmed') {
    return (
      <div className={PLAIN}>
        <p className={RESTART_STATE}>
          {phase === 'dispatching'
            ? 'Asking your home to restart'
            : sawDown
              ? 'Connection lost. Waiting for your home to answer again…'
              : phase === 'unconfirmed'
                ? 'The answer was lost on the way. Do not press it again. Waiting for your home to answer…'
                : 'Restarting. This page will stop responding shortly.'}
        </p>
        <p className={RESTART_NOTE}>
          This page asks every few seconds and says when it is back. If you left it, open it again
          and look at “On for”.
        </p>
      </div>
    )
  }

  return (
    <div className={PLAIN}>
      {phase === 'back' && (
        <p className={cn(RESTART_STATE, 'text-foreground')}>
          Your home answers again. Reload the page to see how long it is on.
        </p>
      )}
      {phase === 'refused' && (
        <p role="alert" className={cn(RESTART_STATE, 'text-danger-ink')}>
          {refusal}
        </p>
      )}
      <Button
        ref={opener}
        type="button"
        variant="outline"
        size="sm"
        onClick={() => {
          setPhase('idle')
          arm()
        }}
      >
        Restart your home
      </Button>
    </div>
  )
}
