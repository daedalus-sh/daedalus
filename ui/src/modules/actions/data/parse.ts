// How a run ended, and the days the pages draw.

export type RunnerOs = 'linux' | 'windows' | 'macos' | 'unknown'

/** `label` is month/day. */
export type DayBucket = { label: string; value: number; failed: number }

export type Ending = 'ok' | 'bad' | 'off' | 'run'

const FAILED = ['failure', 'timed_out', 'startup_failure']

export function ending(status: string, conclusion: string | null): Ending {
  if (status === 'in_progress') return 'run'
  if (status !== 'completed') return 'off'
  if (conclusion === 'success') return 'ok'
  return FAILED.includes(conclusion ?? '') ? 'bad' : 'off'
}

const WORDS: Record<string, string> = {
  success: 'Passed',
  failure: 'Failed',
  timed_out: 'Took too long',
  startup_failure: 'Did not start',
  cancelled: 'Stopped',
  skipped: 'Skipped',
  neutral: 'Done',
  stale: 'Too old',
  action_required: 'Waits for you',
}

export function endingWord(status: string, conclusion: string | null): string {
  if (status === 'in_progress') return 'Running'
  if (status !== 'completed') return 'Waiting'
  return WORDS[conclusion ?? 'neutral'] ?? 'Done'
}

/** "12/23" as a date, in the year that puts it last behind us. */
export function dateOf(label: string, today: Date): string {
  const [m = '1', d = '1'] = label.split('/')
  const day = `${m.padStart(2, '0')}-${d.padStart(2, '0')}`
  const now = today.toLocaleDateString('en-CA')
  const year = Number(now.slice(0, 4))
  return `${String(`${String(year)}-${day}` > now ? year - 1 : year)}-${day}`
}

/** The system a job asked GitHub for; null for a label that names none. */
export function systemOf(label: string): string | null {
  const l = label.toLowerCase()
  if (l.startsWith('ubuntu') || l === 'linux') return 'Linux'
  if (l.startsWith('windows')) return 'Windows'
  if (l.startsWith('macos') || l.startsWith('xcode')) return 'macOS'
  return null
}

/** Where jobs ran: GitHub's systems, and "At home" for a runner of one's own. */
export function placesOf(labels: readonly string[]): string[] {
  const own = labels.some((l) => l.startsWith('self-hosted'))
  // Beside "self-hosted" stand the bare names of its system: they are that runner's, not GitHub's.
  const hosted = labels.filter((l) => l.includes('-') && !l.startsWith('self-hosted'))
  const at = [...new Set(hosted.map(systemOf).filter((s) => s !== null))]
  return own ? ['At home', ...at] : at
}
