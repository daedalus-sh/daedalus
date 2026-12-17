import { cn } from '../lib/cn'
import { CAPTION, MONO_FACE, NOTE } from './tokens'
import { Alert, AlertDescription, AlertTitle } from './ui/alert'
import { Button } from './ui/button'
import { Card, CardContent } from './ui/card'
import { BOARD_TITLE } from './viz/board'
import { Chip } from './viz/stats'

// The controller supplies only outstanding requirements. This component
// never marks one complete. Verify requests fresh evidence from its owner.
export type Step = {
  id: string
  target: string
  mode: 'automatic' | 'approval' | 'guided' | 'unsupported'
  reason: string
  current: string
  desired: string
  impact: string
  undo: string
  instructions: readonly string[]
  settings: 'network' | null
}

type Props = {
  steps: readonly Step[]
  busy: boolean
  onVerify: (id: string) => void
}

const MODES = {
  automatic: { label: 'Automatic', tone: 'muted' },
  approval: { label: 'Requires approval', tone: 'warn' },
  guided: { label: 'Manual setup', tone: 'info' },
  unsupported: { label: 'Unsupported', tone: 'bad' },
} as const

const VALUE = cn(MONO_FACE, 'm-0 select-all whitespace-pre-wrap text-foreground')

export function ApplyPrerequisites({ steps, busy, onVerify }: Props) {
  if (steps.length === 0) return null
  const blocked = steps.some((step) => step.mode === 'unsupported')
  return (
    <Card>
      <CardContent className="flex min-w-0 flex-col gap-3">
        <h2 className={BOARD_TITLE}>Deployment prerequisites</h2>
        {blocked && (
          <Alert variant="destructive">
            <AlertTitle>Apply is blocked</AlertTitle>
            <AlertDescription>
              Choose a compatible target or revise the configuration, then preview again.
            </AlertDescription>
          </Alert>
        )}
        <ul className="m-0 list-none divide-y divide-hairline p-0 text-[0.82rem] [overflow-wrap:anywhere]">
          {steps.map((step) => {
            const { label, tone } = MODES[step.mode]
            const guided = step.mode === 'guided' && !blocked
            return (
              <li key={step.id} className="grid min-w-0 gap-2 py-4 first:pt-0 last:pb-0">
                <div className="flex flex-wrap items-center gap-2">
                  <h3 className={BOARD_TITLE}>{step.target}</h3>
                  <Chip tone={tone}>{label}</Chip>
                </div>
                <p className="m-0">{step.reason}</p>
                <dl className="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1">
                  <dt className={NOTE}>Current</dt>
                  <dd className={VALUE}>{step.current}</dd>
                  <dt className={NOTE}>Desired</dt>
                  <dd className={VALUE}>{step.desired}</dd>
                  <dt className={NOTE}>Impact</dt>
                  <dd className="m-0">{step.impact}</dd>
                  <dt className={NOTE}>Undo</dt>
                  <dd className="m-0">{step.undo}</dd>
                </dl>
                {!blocked && step.mode === 'approval' && (
                  <p className={CAPTION}>
                    Apply will ask for permission on this target. If you decline, dependent changes
                    stay pending.
                  </p>
                )}
                {!blocked && step.mode === 'automatic' && (
                  <p className={CAPTION}>Apply will make this change and check the result.</p>
                )}
                {(guided || step.mode === 'unsupported') && step.instructions.length > 0 && (
                  <div>
                    <p className={NOTE}>
                      {guided
                        ? step.settings === 'network'
                          ? 'Network settings'
                          : 'Steps'
                        : 'Alternatives'}
                    </p>
                    <ol className="m-0 list-decimal space-y-1 pl-5">
                      {Array.from(step.instructions.entries(), ([position, instruction]) => (
                        <li key={position}>{instruction}</li>
                      ))}
                    </ol>
                  </div>
                )}
                {guided && (
                  <div className="flex flex-wrap items-center gap-3">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      aria-label={`Verify on ${step.target}`}
                      disabled={busy}
                      onClick={() => onVerify(step.id)}
                    >
                      Verify
                    </Button>
                    <p className={CAPTION}>
                      Dependent changes wait for verification on this target.
                    </p>
                  </div>
                )}
              </li>
            )
          })}
        </ul>
      </CardContent>
    </Card>
  )
}
