import type { PlacedApp } from '../../host/controller/generated'
import type { DotState } from '../viz'

/** How an app on another computer stands, in one sentence, and what to know of it. */
export function says(p: PlacedApp): { dot: DotState; words: string; sub: string | null } {
  const on = p.computerName
  const back = (what: string) => (p.reached ? null : `${what} when ${on} is back.`)
  if (p.gone)
    return {
      dot: 'warn',
      words: `${on} is no longer one of your computers`,
      sub: `What ${p.name} kept there is still on it.`,
    }
  switch (p.now) {
    case 'waiting':
      return {
        dot: 'run',
        words: p.reached ? `Asking ${on}` : `Waits for ${on}`,
        sub: back('It starts'),
      }
    case 'starting':
      return { dot: 'run', words: `Starting on ${on}`, sub: p.said }
    case 'leaving':
      return {
        dot: 'run',
        words: p.deleting ? `Being deleted from ${on}` : `Being taken off ${on}`,
        sub: p.said ?? back('It goes'),
      }
    case 'runs':
      return {
        dot: p.reached ? 'ok' : 'off',
        words: `Runs on ${on}`,
        sub: p.reached ? p.said : `${on} is asleep or off now.`,
      }
    case 'off':
      return { dot: 'off', words: 'Off', sub: `Its data is still on ${on}.` }
    case 'refused':
      return {
        dot: 'bad',
        words: `It did not start on ${on}`,
        sub: `${p.refused ?? ''} Nothing of it is there.`.trim(),
      }
  }
}

/** It can still change by itself. */
export const moving = (p: PlacedApp): boolean =>
  !p.gone && (p.now === 'waiting' || p.now === 'starting' || p.now === 'leaving')

/** Another computer has it, or is to have it. */
export const elsewhere = (p: PlacedApp): boolean => p.now !== 'refused'
