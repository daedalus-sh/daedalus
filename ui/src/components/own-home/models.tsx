import { useState } from 'react'
import type { ModelsAt, OwnHome } from '../../host/controller/generated'
import { setHomeModelsFn } from '../../server/home'
import { ERROR_NOTE } from '../settings/shared'
import { Toggle } from '../slider'
import { useAction } from '../use-action'

const NOTE = 'm-0 mt-1 text-note text-muted-foreground'

/** The AI models of a home that one computer keeps: which there are, on which computer, and whether
 * it may answer. Only this computer's switch is here; another's is on that computer. */
export function Models({
  at,
  onTold,
}: {
  at: NonNullable<OwnHome['models']>
  onTold: (h: OwnHome) => void
}) {
  return (
    <>
      <ul className="m-0 list-none p-0">
        {at.computers.map((c) => (
          <li
            key={c.here ? '' : c.name}
            className="border-border border-t py-4 first:border-t-0 first:pt-0"
            data-models-at={c.here ? 'here' : c.name}
            data-allows={c.allows}
          >
            {c.here ? <Here at={c} onTold={onTold} /> : <There at={c} />}
          </li>
        ))}
      </ul>
      <p className={NOTE}>
        A question never leaves your home, and it wakes no computer that is asleep.
        {at.address !== null && (
          <>
            {' '}
            A program on this computer asks at{' '}
            <code className="break-all text-foreground">{at.address}/v1</code>.
          </>
        )}
      </p>
    </>
  )
}

const There = ({ at }: { at: ModelsAt }) => (
  <>
    <h3 className="m-0 break-words text-body font-semibold">{at.name}</h3>
    <Says at={at} />
  </>
)

function Here({ at, onTold }: { at: ModelsAt; onTold: (h: OwnHome) => void }) {
  const { run, busy, error } = useAction()
  const [asked, ask] = useState(at.allows)
  const set = (on: boolean) => {
    ask(on)
    void run(() => setHomeModelsFn({ data: { on } }), { invalidate: false, onDone: onTold })
  }
  return (
    <>
      <div>
        <Toggle
          label={at.name}
          hint="Models on this computer may answer"
          checked={busy ? asked : at.allows}
          disabled={busy}
          onChange={set}
        />
      </div>
      <Says at={at} />
      {error !== null && <p className={`${ERROR_NOTE} mt-2`}>{error}</p>}
    </>
  )
}

const Says = ({ at }: { at: ModelsAt }) => (
  <>
    {at.models.length > 0 && at.allows && (
      <p className="m-0 mt-0.5 break-words text-ui text-muted-foreground">{at.models.join(', ')}</p>
    )}
    {at.why !== null && <p className="m-0 mt-1 text-pretty text-note">{at.why}</p>}
  </>
)
