import type { MeetView } from '../../lib/client/computer'
import { Button } from '../ui/button'
import type { Here } from './use-computer'

// This computer after a code was entered: the home it found, a yes here and one there, and an
// administrator's word that this computer trusts it. Its service does the talking
// (agent/src/meeting/join.rs).

const LINE = 'm-0 text-pretty text-body text-muted-foreground'

/** Null when there is nothing under way, and the field is there to use. */
export function Meet({ here, meet }: { here: Here; meet: MeetView }) {
  const { ask, busy } = here
  const name = meet.home?.name ?? 'Your home'
  const stop = (
    <Button variant="outline" disabled={busy} onClick={() => ask({ do: 'end_meet' })}>
      Stop
    </Button>
  )
  if (meet.stage === 'looking')
    return (
      <div className="flex flex-col items-start gap-4" role="status">
        <p className={LINE}>Looking for your home…</p>
        {stop}
      </div>
    )
  if (meet.stage === 'met')
    return (
      <div className="flex flex-col items-start gap-4">
        <div>
          <h2 className="m-0 text-section">Is {name} your home?</h2>
          <p className={LINE}>
            Your code led there. In this version every computer belongs to you.
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button disabled={busy} onClick={() => ask({ do: 'answer', mine: true })}>
            It is mine
          </Button>
          <Button
            variant="ghost"
            disabled={busy}
            onClick={() => ask({ do: 'answer', mine: false })}
          >
            I do not know it
          </Button>
        </div>
      </div>
    )
  if (meet.stage === 'waiting')
    return (
      <div className="flex flex-col items-start gap-4" role="status">
        <div>
          <h2 className="m-0 text-section">Now say yes at home</h2>
          <p className={LINE}>Where the code is shown, Daedalus asks if this computer is yours.</p>
        </div>
        {stop}
      </div>
    )
  if (meet.stage === 'joined')
    return (
      <div className="flex flex-col items-start gap-4">
        <div>
          <h2 className="m-0 text-section">{name} knows this computer</h2>
          <p className={LINE}>An administrator of this computer has the last word.</p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button disabled={busy} onClick={() => ask({ do: 'finish_join' })}>
            {busy ? 'Joining' : 'Finish joining'}
          </Button>
          {stop}
        </div>
      </div>
    )
  return null
}
