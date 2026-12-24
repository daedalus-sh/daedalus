import { useRouter } from '@tanstack/react-router'
import { useState } from 'react'

import type { SessionHostLine } from '../../../host/session-host'
import { cn } from '../../../lib/cn'
import { fetchSessionHostFn, restartSessionHostFn } from '../../../server/nodes'
import { ArmedConfirm } from '../../armed-confirm'
import { useRootAction } from '../../root-action'
import { ASIDE, ERROR_NOTE, INSET, NOTE_SHOWN } from '../../settings/shared'
import { plain } from '../../this-computer/words'
import { Button } from '../../ui/button'
import { useArmed, useOpener } from '../../use-armed'
import type { LineRow } from '../kit'
import { State } from '../overview'
import { dotOf } from '../runs'

// The session host on one line (host/session-host.ts): how it stands, which
// build runs, the terminals it holds and the machines connected, and the
// restart. A restart ends every live terminal, so it is armed first and the
// confirm counts them afresh rather than trusting the count the page loaded.

/** Long enough to read the count; disarms on its own after. */
const ARM_MS = 30_000

/** How the session host stands, and under it the build that runs and what it holds. */
export const sessionHostRow = (line: SessionHostLine): LineRow => ({
  k: 'Terminals',
  v: <State dot={dotOf(line.tone)}>{plain(line.chip)}</State>,
  sub: (
    <>
      {[line.version === null ? null : `Version ${line.version}`, ...line.facts]
        .filter((x) => x !== null)
        .join(', ')}
      {line.restartPending && '. A new version waits for a restart'}
      {line.error !== null && <span className="block text-danger-ink">{line.error}</span>}
    </>
  ),
})

/**
 * The restart, armed first. It sits with the section's other actions in its
 * foot band, not inside the row: one place for a section's buttons.
 */
export function SessionHostRestart({ line }: { line: SessionHostLine }) {
  const router = useRouter()
  const [armed, arm, disarm] = useArmed(ARM_MS)
  // The confirm's own reading, taken as it arms; the loaded line until it lands.
  const [fresh, setFresh] = useState<SessionHostLine | null>(null)
  const { running, answer, start } = useRootAction({
    onSettle: () => {
      void router.invalidate()
    },
  })

  const button = useOpener(armed || running)

  if (armed) {
    return (
      <ArmedConfirm
        ms={ARM_MS}
        className={cn(INSET, 'basis-full')}
        costClassName={NOTE_SHOWN}
        noteClassName={ASIDE}
        cost={(fresh ?? line).confirm}
        confirm="Restart now"
        onConfirm={() => {
          disarm()
          start(() => restartSessionHostFn())
        }}
        onCancel={disarm}
      />
    )
  }
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <Button
        ref={button}
        size="sm"
        variant="outline"
        disabled={running}
        onClick={() => {
          setFresh(null)
          arm()
          void fetchSessionHostFn().then(setFresh, () => undefined)
        }}
      >
        {running ? 'Restarting terminals' : 'Restart terminals…'}
      </Button>
      {answer?.outcome === 'done' && (
        <span role="status" className={NOTE_SHOWN}>
          The terminals restarted.
        </span>
      )}
      {answer !== null && answer.outcome !== 'done' && (
        <span role="alert" className={ERROR_NOTE}>
          {answer.detail === '' ? 'The terminals did not restart.' : answer.detail}
        </span>
      )}
    </span>
  )
}
