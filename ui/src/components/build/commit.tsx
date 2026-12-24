import { useState } from 'react'
import type { BuildCommit } from '../../lib/build-display'
import { cn } from '../../lib/cn'
import { OutIcon } from '../out-icon'
import { CELL_MONO, TABLE, TABLE_ROW_DENSE, TableMore } from '../table'
import { Section } from '../viz'

const FOLDED = 8

/** What the build was of: the rest of its message, and the files it changed. */
export function CommitSays({ commit, compare }: { commit: BuildCommit; compare: string }) {
  const [all, setAll] = useState(false)
  const rest = commit.message.split('\n').slice(1).join('\n').trim()
  const { files } = commit
  return (
    <>
      {rest !== '' && (
        <p className="m-0 max-w-[44rem] whitespace-pre-line [overflow-wrap:anywhere]">{rest}</p>
      )}
      {files.length > 0 && (
        <Section
          title={
            <>
              Files{' '}
              <span className="font-normal text-muted-foreground">
                {String(files.length)}
                {commit.moreFiles ? '+' : ''}
              </span>
            </>
          }
          aside={
            <span className="inline-flex items-baseline gap-4">
              <Lines added={commit.added} removed={commit.removed} />
              <a
                href={compare}
                target="_blank"
                rel="noreferrer"
                className="relative before:absolute before:-inset-x-1 before:-inset-y-2.5"
              >
                See every line <OutIcon />
              </a>
            </span>
          }
        >
          <ul className={TABLE} aria-label="Changed files">
            {(all ? files : files.slice(0, FOLDED)).map((f) => (
              <li
                key={f.path}
                className={cn(
                  TABLE_ROW_DENSE,
                  'last:border-b-0 flex items-center justify-between gap-5',
                )}
              >
                <span className={cn(CELL_MONO, 'text-foreground')} title={f.path}>
                  {f.path}
                </span>
                <Lines added={f.added} removed={f.removed} />
              </li>
            ))}
            {files.length > FOLDED && (
              <TableMore
                open={all}
                onToggle={() => setAll(!all)}
                more={`Show all ${String(files.length)}`}
                less="Show the first only"
              />
            )}
          </ul>
        </Section>
      )}
    </>
  )
}

function Lines({ added, removed }: { added: number | null; removed: number | null }) {
  if (added === null && removed === null) return null
  return (
    <span className="flex-none whitespace-nowrap text-muted-foreground text-ui tabular-nums">
      +{String(added ?? 0)} −{String(removed ?? 0)}
    </span>
  )
}
