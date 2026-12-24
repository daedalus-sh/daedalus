import { ChevronRightIcon, GitBranchIcon } from 'lucide-react'
import type { Repo } from '../../lib/apps/replies'
import { daysAgo } from '../../lib/format'
import { AppIcon } from '../controls'
import { Face } from '../home/rows'
import { Chip } from '../viz'

/** One repository in the list: its name, what it is, and when it last changed. */
export function RepoCells({ repo, taken }: { repo: Repo; taken: boolean }) {
  return (
    <>
      {taken ? (
        <AppIcon name={repo.name} hasIcon size={32} />
      ) : (
        <Face icon={GitBranchIcon} size={32} />
      )}
      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 items-center gap-2">
          <b className="truncate font-semibold">{repo.name}</b>
          {repo.archived && <Chip>Archived</Chip>}
        </span>
        <span className="block truncate text-muted-foreground text-ui">
          {[repo.description, repo.language, repo.private ? 'private' : null]
            .filter((x) => x !== null && x !== '')
            .join(', ')}
        </span>
      </span>
      <span className="flex-none whitespace-nowrap text-muted-foreground text-ui first-letter:uppercase">
        {taken ? (
          'Here already'
        ) : repo.pushedAt ? (
          <>
            <span className="max-rail:hidden">Changed </span>
            {when(repo.pushedAt)}
          </>
        ) : (
          'Empty'
        )}
      </span>
      <ChevronRightIcon aria-hidden="true" className="-ml-1 size-4 flex-none text-faint" />
    </>
  )
}

function when(iso: string): string {
  const days = Math.round((Date.now() - new Date(iso).getTime()) / 86_400_000)
  if (days < 30) return daysAgo(days)
  return new Date(iso).toLocaleDateString('en-GB', { month: 'short', year: 'numeric' })
}
