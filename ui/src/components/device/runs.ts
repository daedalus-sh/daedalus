import type { RunnerRun } from '../../host/controller/generated'
import type { DotState } from '../viz'

/** A job that is on now. */
export const isLive = (r: RunnerRun): boolean => r.phase === 'running' || r.phase === 'preparing'

export const dotOf = (tone: string): DotState =>
  tone === 'ok' || tone === 'warn' || tone === 'bad' ? tone : tone === 'info' ? 'run' : 'off'

/** A step of a job in words: "Post Run actions/checkout@3d3c42e…" is the end of `checkout`. */
export function stepSaid(step: string | null): string {
  if (step === null) return 'Starting'
  const s = step.replace(/@[\w./-]+$/, '').replace(/^Run (?:[\w.-]+\/)+([\w.-]+)$/, 'Run $1')
  if (/^(Post |Complete job)/.test(s)) return 'Finishing'
  return s === 'Set up job' ? 'Starting' : s
}
