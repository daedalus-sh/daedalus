import { CheckIcon, XIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { cn } from '../../lib/cn'
import { REBOOT_REQUIRED } from '../../lib/reboot-required'
import { STEPS, stepAt } from '../../lib/updates'
import { MONO_FACE } from '../tokens'

// One update while it runs, and how it ended.

type Ran = {
  state: string
  phase: string
  error: string
  commit: string | null
}

/** The steps of a run: done, going, or where it stopped. */
export function Steps({ status, only }: { status: Ran; only?: readonly string[] }) {
  const steps = STEPS.filter(([p]) => only === undefined || p.some((x) => only.includes(x)))
  const now = STEPS[stepAt(status.phase)]
  const at = now === undefined ? -1 : steps.indexOf(now)
  const back = status.phase === 'rolling-back'
  return (
    <ol className="m-0 list-none p-0 text-body">
      {steps.map(([p, says], i) => {
        const ended = status.state === 'done' || i < at || back
        const here = !ended && i === at
        const bad = here && status.state === 'failed'
        return (
          <li
            key={p[0]}
            aria-current={here ? 'step' : undefined}
            className={cn(
              'flex min-h-9 items-center gap-3',
              !ended && !here && 'text-faint',
              here && 'font-semibold',
            )}
          >
            <span className="grid size-4 flex-none place-items-center">
              {ended ? (
                <CheckIcon aria-hidden="true" className="size-4 text-muted-foreground" />
              ) : bad ? (
                <XIcon aria-hidden="true" className="size-4 text-danger-ink" />
              ) : (
                <span
                  className={cn(
                    'size-2 rounded-full bg-border',
                    here && 'animate-pulse bg-foreground motion-reduce:animate-none',
                  )}
                />
              )}
            </span>
            {says}
          </li>
        )
      })}
      {back && (
        <li aria-current="step" className="flex min-h-9 items-center gap-3 font-semibold">
          <span className="grid size-4 place-items-center">
            <span className="size-2 animate-pulse rounded-full bg-foreground motion-reduce:animate-none" />
          </span>
          Putting the old version back
        </li>
      )}
    </ol>
  )
}

/** How a run ended, in one sentence. */
export function ranSays(s: Ran, name: string, many: boolean): { title: string; says: string } {
  if (s.state === 'running') return { title: `Updating ${name}`, says: 'You can leave this page.' }
  if (s.state === 'failed')
    return s.commit === null || s.commit === ''
      ? { title: `${name} did not change`, says: 'It stopped before anything was touched.' }
      : {
          title: `${name} went back`,
          says: 'The new version did not come up well, so the old one runs again.',
        }
  if (s.phase === REBOOT_REQUIRED)
    return { title: `${name} waits for a restart`, says: 'It starts with the next one.' }
  return {
    title: `${name} ${many ? 'are' : 'is'} up to date`,
    says: s.phase === 'no-change' ? 'That version ran already.' : 'The new version answers.',
  }
}

/** What the run itself wrote, when it did not simply end well. */
export function Wrote({ status }: { status: Ran }): ReactNode {
  if (status.error === '') return null
  return (
    <pre
      className={cn(
        MONO_FACE,
        'm-0 max-h-60 overflow-auto whitespace-pre-wrap rounded-[14px] bg-raised px-[18px] py-4 text-note',
      )}
    >
      {status.error}
    </pre>
  )
}
