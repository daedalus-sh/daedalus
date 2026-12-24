import { useRouter } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import { num } from '../../lib/format'
import { dayOf, timeOf } from '../../lib/home'
import type { UpdatesData } from '../../modules/system/data/updates'
import { checkUpdatesFn } from '../../server/updates'
import { useWaiting } from '../home/reads'
import { useNow } from '../poll'
import { useRootAction } from '../root-action'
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

/** How often the page reads what the look found, and how long it goes on. */
const EVERY_MS = 15_000
const AT_MOST_MS = 30 * 60_000

/** Looks now for what the daily look would find. It asks every registry in turn, which takes minutes. */
export function CheckNow({ at }: { at: string | null }) {
  const router = useRouter()
  // When the last look was, as the press found it: a later one is this one's end.
  const [since, setSince] = useState<{ at: string | null } | null>(null)
  const { running, answer, start } = useRootAction({
    onSettle: (a) => {
      if (a.outcome !== 'done') setSince(null)
    },
  })
  const looking = since !== null && since.at === at
  useEffect(() => {
    if (!looking || running) return
    const read = setInterval(() => void router.invalidate(), EVERY_MS)
    const stop = setTimeout(() => setSince(null), AT_MOST_MS)
    return () => {
      clearInterval(read)
      clearTimeout(stop)
    }
  }, [looking, running, router])
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <button
        type="button"
        className="relative cursor-pointer font-medium before:absolute before:-inset-x-2 before:-inset-y-2.5 hover:text-foreground disabled:cursor-default disabled:font-normal disabled:hover:text-muted-foreground"
        disabled={looking}
        onClick={() => {
          setSince({ at })
          start(() => checkUpdatesFn())
        }}
      >
        {looking ? 'Looking, a few minutes' : 'Check now'}
      </button>
      {answer !== null && answer.outcome !== 'done' && (
        <span role="alert" className="text-danger-ink">
          {answer.detail || 'It could not be asked.'}
        </span>
      )}
    </span>
  )
}
