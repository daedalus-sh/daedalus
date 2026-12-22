// The pure half of the Actions page: the shapes its boards draw, and the words
// and tones for how a run ended.

type RunStatus = 'queued' | 'in_progress' | 'completed' | 'waiting' | 'pending' | 'requested'

export type RunnerOs = 'linux' | 'windows' | 'macos' | 'unknown'

export type DayBucket = { label: string; value: number; failed: number }

/** GitHub's conclusions, as a tone for a chip. */
export function conclusionTone(
  status: RunStatus | string,
  conclusion: string | null,
): 'ok' | 'bad' | 'warn' | 'muted' | 'accent' {
  if (status !== 'completed') return 'accent'
  switch (conclusion) {
    case 'success':
      return 'ok'
    case 'failure':
    case 'timed_out':
    case 'startup_failure':
      return 'bad'
    case 'cancelled':
    case 'action_required':
    case 'stale':
      return 'warn'
    default:
      return 'muted'
  }
}

/** The word the chip shows. */
export function conclusionWord(status: RunStatus | string, conclusion: string | null): string {
  if (status === 'in_progress') return 'running'
  if (
    status === 'queued' ||
    status === 'waiting' ||
    status === 'pending' ||
    status === 'requested'
  ) {
    return status
  }
  return (conclusion ?? 'done').replace(/_/g, ' ')
}
