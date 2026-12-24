import type { Command } from '../host/controller/generated'
import { sendNodeCommandFn } from '../server/nodes'
import { Button } from './ui/button'
import { useAction } from './use-action'

// One button that sends a computer one instruction (server/nodes.ts `sendNodeCommandFn`), and says what
// became of it: taken now, or kept for its next connection.

const QUEUED = 'It is away. It gets this when it is back.'

export function NodeCommandButton({
  id,
  command,
  label,
  doing,
  done,
  note,
  className,
}: {
  id: string
  command: Command
  label: string
  /** The button's word while the computer is asked. */
  doing: string
  /** What is so once the computer took it. */
  done: string
  /** What the instruction does, shown until it is sent. */
  note?: string
  className?: string
}) {
  const { run, busy, error, notice } = useAction()
  const said = error ?? notice
  const send = () => {
    run(() => sendNodeCommandFn({ data: { id, command } }), {
      invalidate: false,
      notice: (r) => (r.delivered ? done : QUEUED),
    })
  }
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <Button size="sm" variant="outline" className={className} disabled={busy} onClick={send}>
        {busy ? doing : label}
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
