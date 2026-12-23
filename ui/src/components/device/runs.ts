import type { RunnerRun } from '../../host/controller/generated'
import type { DotState } from '../viz'

/** A job that is on now. */
export const isLive = (r: RunnerRun): boolean => r.phase === 'running' || r.phase === 'preparing'

export const dotOf = (tone: string): DotState =>
  tone === 'ok' || tone === 'warn' || tone === 'bad' ? tone : tone === 'info' ? 'run' : 'off'
