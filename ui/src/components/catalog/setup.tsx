import type { SetupStep } from '../../lib/operation-types'
import { OutIcon } from '../out-icon'
import { MONO } from '../tokens'
import { Dot, type DotState } from '../viz'

const DONE: Record<SetupStep['state'], readonly [DotState, string]> = {
  provided: ['ok', 'Done'],
  missing: ['warn', 'To do'],
  manual: ['off', 'You check it'],
}

/** In order: what to do, where, what to enter, and how it is known done. */
export function Setup({ steps }: { steps: readonly SetupStep[] }) {
  return (
    <ol className="m-0 list-none p-0">
      {steps.map((s, i) => {
        const [dot, word] = DONE[s.state]
        return (
          <li
            key={s.id}
            className="flex items-baseline gap-3 border-border border-b py-2.5 last:border-b-0"
          >
            <span className="mt-2 flex self-start">
              <Dot state={dot} />
            </span>
            <div className="grid min-w-0 flex-1 gap-1">
              <span>
                {String(i + 1)}. {s.text}
              </span>
              {s.url !== null && (
                <a
                  className="text-ui [overflow-wrap:anywhere]"
                  href={s.url}
                  target="_blank"
                  rel="noreferrer noopener"
                >
                  {s.url} <OutIcon />
                </a>
              )}
              {Object.entries(s.values).map(([k, v]) => (
                <span key={k} className="text-ui [overflow-wrap:anywhere]">
                  <span className="text-muted-foreground">{k}</span>{' '}
                  <code className={MONO}>{v}</code>
                </span>
              ))}
              {s.slot !== null && (
                <span className="text-muted-foreground text-ui">
                  Kept as the secret <code className={MONO}>{s.slot}</code>
                </span>
              )}
              {s.verify !== null && (
                <span className="text-muted-foreground text-ui">Done when {s.verify}</span>
              )}
            </div>
            <span className="flex-none text-muted-foreground text-ui">{word}</span>
          </li>
        )
      })}
    </ol>
  )
}
