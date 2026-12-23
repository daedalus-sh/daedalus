import { useVerdict } from '../home/reads'
import { Soon } from '../skeleton'
import { Dot, type DotState } from '../viz'

const DOT: Record<string, DotState> = { down: 'bad', attention: 'warn' }

/** How everything is, in the controller's own words; the same on every page that says it. */
export function VerdictLine() {
  const { value, failed } = useVerdict()
  if (value === null) return failed ? 'How it is could not be read now' : <Soon w={220} />
  const { status, says } = value.home
  return (
    <span className="inline-flex items-center gap-2">
      <Dot state={DOT[status] ?? 'ok'} />
      {says.replace(/\.$/, '')}
    </span>
  )
}
