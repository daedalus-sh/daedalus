import type { ReactNode } from 'react'
import { OutIcon } from '../../../components/out-icon'
import { useNow } from '../../../components/poll'
import { Dot, Section } from '../../../components/viz'
import { DASH, duration, num } from '../../../lib/format'
import type { Access, AnonBudget } from '../data/github'
import { type DayBucket, dateOf, ending, endingWord } from '../data/parse'

/** How a run ended, or that it goes. */
export function Ended({ status, conclusion }: { status: string; conclusion: string | null }) {
  return (
    <span className="inline-flex items-center gap-2 whitespace-nowrap">
      <Dot state={ending(status, conclusion)} />
      {endingWord(status, conclusion)}
    </span>
  )
}

/** A link that leaves for GitHub, inside a sentence or a fact. */
export function Out({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a href={href} target="_blank" rel="noreferrer" className="text-foreground hover:underline">
      {children} <OutIcon />
    </a>
  )
}

export const took = (seconds: number | null): string =>
  seconds === null ? DASH : duration(seconds)

export const osWord = (os: string): string =>
  ({ linux: 'Linux', windows: 'Windows', macos: 'macOS' })[os] ?? 'Not named'

/** The days a chart draws. */
export const daily = (days: readonly DayBucket[]) => {
  const today = new Date()
  return days.map((d) => ({ date: dateOf(d.label, today), value: d.value, failed: d.failed }))
}

const WHY: Record<Access, string> = {
  app: 'Read',
  public: 'Read as anyone',
  'needs-actions': 'Not allowed yet',
  budget: 'Later: GitHub let no more reads through this hour',
  denied: 'GitHub said no',
  unreachable: 'GitHub did not answer',
}
export const accessWord = (a: Access): string => WHY[a]

/** What could not be read, and the way to let Daedalus in. Nothing when all was read. */
export function NotRead({
  unreadable,
  publicRepos,
  budget,
}: {
  unreadable: { repo: string; url: string; access: Access }[]
  publicRepos: number
  budget: AnonBudget
}) {
  const now = useNow(false)
  if (unreadable.length === 0 && publicRepos === 0) return null
  const back =
    budget.resetAt === 0 || now === null
      ? null
      : Math.max(0, Math.round((budget.resetAt - now) / 60_000))
  return (
    <Section title="What Daedalus may not see" aside={num(unreadable.length + publicRepos)}>
      <ul className="m-0 list-none p-0">
        {unreadable.map((u) => (
          <li
            key={u.repo}
            className="flex min-h-11 items-center justify-between gap-4 border-border border-b text-ui last:border-b-0"
          >
            <Out href={`${u.url}/actions`}>{u.repo}</Out>
            <span className="text-right text-muted-foreground">{accessWord(u.access)}</span>
          </li>
        ))}
      </ul>
      {publicRepos > 0 && (
        <p className="m-0 text-muted-foreground text-ui">
          {`${num(publicRepos)} public projects were read as anyone may, 60 reads an hour`}
          {budget.remaining === null ? '' : `, ${num(budget.remaining)} left`}
          {budget.spent && back !== null ? `, more in ${num(back)} min` : ''}.
        </p>
      )}
      <p className="m-0 max-w-[68ch] text-muted-foreground text-ui">
        To let it in: on <Out href="https://github.com/settings/apps">GitHub, your Apps</Out>, open
        Daedalus, then Permissions, Repository permissions, set Actions to Read-only and save. Then
        accept it on <Out href="https://github.com/settings/installations">Installed Apps</Out>.
      </p>
    </Section>
  )
}
