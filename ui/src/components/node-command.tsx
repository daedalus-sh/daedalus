import type { Command } from '../host/controller/generated'
import { sendNodeCommandFn } from '../server/nodes'
import { Button } from './ui/button'
import { useAction } from './use-action'

// One button that sends a computer one instruction (server/nodes.ts `sendNodeCommandFn`), and says what
// became of it: taken now, or kept for its next connection.

const OUTCOME = {
  delivered: 'Done.',
  queued: 'It is away. It gets this when it is back.',
} as const

export function NodeCommandButton({
  id,
  command,
  label,
  note,
  className,
}: {
  id: string
  command: Command
  label: string
  /** What the instruction does, shown until it is sent. */
  note?: string
  className?: string
}) {
  const { run, busy, error, notice } = useAction()
  const said = error ?? notice
  const send = () => {
    run(() => sendNodeCommandFn({ data: { id, command } }), {
      invalidate: false,
      notice: (r) => (r.delivered ? OUTCOME.delivered : OUTCOME.queued),
    })
  }
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <Button size="sm" variant="outline" className={className} disabled={busy} onClick={send}>
        {label}
      </Button>
      {said !== null ? (
        <span
          className={
            error !== null ? 'text-note text-danger-ink' : 'text-note text-muted-foreground'
          }
        >
          {said}
        </span>
      ) : (
        note !== undefined && <span className="text-note text-muted-foreground">{note}</span>
      )}
    </span>
  )
}
