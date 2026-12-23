import { useState } from 'react'
import { cn } from '../../lib/cn'
import type { CommitGap, ReleaseNote } from '../../lib/dashboard/github'
import type { UpdateNotes } from '../../lib/dashboard/update-rows'
import { breaksOf, dateOf, plain, readGap } from '../../lib/updates'
import { OutIcon } from '../out-icon'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { Dot } from '../viz'

// What an update brings, written out: what can break, each version with its notes, and the one you run.

const FEW = 8

function Items({ items }: { items: readonly string[] }) {
  const [all, setAll] = useState(false)
  const list = all ? items : items.slice(0, FEW)
  return (
    <>
      <ul className="m-0 flex list-none flex-col gap-1 p-0">
        {list.map((it, i) => (
          <li
            // biome-ignore lint/suspicious/noArrayIndexKey: notes never change order.
            key={i}
            className="relative pl-4 [overflow-wrap:anywhere] before:absolute before:top-[9px] before:left-[3px] before:size-1 before:rounded-full before:bg-faint"
          >
            {it}
          </li>
        ))}
      </ul>
      {list.length < items.length && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="-ml-3 mt-1"
          onClick={() => setAll(true)}
        >
          {`Show ${String(items.length - list.length)} more`}
        </Button>
      )}
    </>
  )
}

export function Version({ r, mine = false }: { r: ReleaseNote; mine?: boolean }) {
  return (
    <article className={cn('flex flex-col gap-3 text-body', mine && 'text-muted-foreground')}>
      <header className="flex flex-wrap items-baseline gap-x-2.5">
        <h3 className="m-0 font-bold text-[18px] leading-6">{plain(r.version)}</h3>
        <time dateTime={r.date} className="text-muted-foreground text-ui">
          {dateOf(r.date)}
        </time>
      </header>
      {r.sections.length === 0 && (
        <p className="m-0 text-muted-foreground">No notes were written for this version.</p>
      )}
      {r.sections.map((s, i) => (
        // A heading can stand twice in one version.
        <section key={`${String(i)} ${s.name}`}>
          {s.name !== '' && <h4 className="m-0 mb-1 font-semibold text-body">{s.name}</h4>}
          <Items items={s.items} />
        </section>
      ))}
      {r.truncated && r.url !== '' && (
        <p className="m-0 text-ui">
          <a href={r.url} target="_blank" rel="noreferrer" className="text-muted-foreground">
            The rest of these notes <OutIcon />
          </a>
        </p>
      )}
    </article>
  )
}

/** What the notes say can break; nothing when they name nothing. */
export function Breaks({ ahead }: { ahead: readonly ReleaseNote[] }) {
  const list = breaksOf(ahead)
  if (list.length === 0) return null
  return (
    <section className="rounded-[14px] bg-raised px-[18px] py-4">
      <h3 className="m-0 flex items-center gap-2.5 font-bold text-body">
        <Dot state="warn" />
        Read before you update
      </h3>
      <ul className="m-0 mt-1.5 flex list-none flex-col gap-1.5 p-0 pl-[17px] text-body">
        {list.map((b, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: notes never change order.
          <li key={i} className="flex items-baseline gap-4">
            <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{b.says}</span>
            {ahead.length > 1 && (
              <span className="flex-none text-note text-muted-foreground tabular-nums">
                {b.version}
              </span>
            )}
          </li>
        ))}
      </ul>
    </section>
  )
}

function Here({ version }: { version: string }) {
  return (
    <p className="m-0 flex items-center gap-3.5 font-semibold text-ui after:h-px after:flex-1 after:bg-border">
      {`You run ${plain(version)}`}
    </p>
  )
}

function Commits({ build }: { build: CommitGap }) {
  const list = [...build.behind].reverse()
  return (
    <>
      {list.length > 0 && (
        <ul className="m-0 list-none p-0">
          {list.map((c) => (
            <li
              key={c.sha}
              className="flex min-h-11 items-center gap-4 border-border border-t py-2 text-ui first:border-t-0"
            >
              <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{c.subject}</span>
              {c.url === '' ? (
                <span className={cn(MONO, 'flex-none text-muted-foreground')}>{c.sha}</span>
              ) : (
                <a
                  className={cn(MONO, 'flex-none text-muted-foreground')}
                  href={c.url}
                  target="_blank"
                  rel="noreferrer"
                >
                  {c.sha}
                </a>
              )}
              <time dateTime={c.date} className="w-14 flex-none text-right text-muted-foreground">
                {dateOf(c.date)}
              </time>
            </li>
          ))}
        </ul>
      )}
      {list.length === 0 && (
        <p className="m-0 text-body text-muted-foreground">
          {build.note ?? 'No change was made since this version.'}
        </p>
      )}
      {build.running !== null && <Here version={build.running} />}
    </>
  )
}

/** Everything that was written about the versions between the one that runs and the chosen one. */
export function Written({ notes, to }: { notes: UpdateNotes; to: string | null }) {
  const { gap, build, repo } = notes
  if (gap === null && build !== null)
    return (
      <div className="flex flex-col gap-7">
        <Commits build={build} />
      </div>
    )
  if (gap === null)
    return <p className="m-0 text-body text-muted-foreground">Nobody wrote notes for this one.</p>
  const { ahead, mine } = readGap(gap, to)
  return (
    <div className="flex flex-col gap-9">
      <Breaks ahead={ahead} />
      {ahead.map((r) => (
        <Version key={r.version} r={r} />
      ))}
      {ahead.length === 0 && mine === null && (
        <p className="m-0 text-body text-muted-foreground">
          {gap.note ?? 'No notes were published for this version.'}
        </p>
      )}
      {gap.installed !== null && <Here version={gap.installed} />}
      {mine !== null && <Version r={mine} mine />}
      {repo !== null && /^[\w.-]+\/[\w.-]+$/.test(repo) && (
        <p className="m-0 font-semibold text-ui">
          <a
            href={`https://github.com/${repo}/releases`}
            target="_blank"
            rel="noreferrer"
            className="text-foreground"
          >
            All versions on GitHub <OutIcon />
          </a>
        </p>
      )}
      {notes.anonymous !== undefined && (
        <p className="m-0 text-muted-foreground text-ui">{notes.anonymous}</p>
      )}
    </div>
  )
}
