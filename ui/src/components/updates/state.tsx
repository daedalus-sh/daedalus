import { num } from '../../lib/format'
import { dayOf, timeOf } from '../../lib/home'
import type { UpdatesData } from '../../modules/system/data/updates'
import { useWaiting } from '../home/reads'
import { useNow } from '../poll'
import { Soon } from '../skeleton'

/** How many updates wait, the count Home says too, and when the server last looked. */
export function UpdatesLine({ d }: { d: UpdatesData | null }) {
  const { value } = useWaiting()
  const now = useNow(false) ?? Date.now()
  if (value === null) return <Soon w={190} />
  const n = value.things.find((t) => t.kind === 'updates')?.count ?? 0
  const at = d?.checkedAt == null ? Number.NaN : new Date(d.checkedAt).getTime() / 1000
  const says = value.unread.includes('updates')
    ? 'What is new could not be read now'
    : n === 0
      ? 'Everything is up to date'
      : `${num(n)} ready`
  const day = Number.isNaN(at) ? null : dayOf(at, now)
  const looked =
    d === null
      ? ''
      : day === null
        ? ', never looked'
        : `, looked ${/^(Today|Yesterday)$/.test(day) ? day.toLowerCase() : day} at ${timeOf(at)}`
  return `${says}${looked}`
}
