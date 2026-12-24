import { useEffect, useState } from 'react'
import { type BuildCommit, sha7 } from '../../lib/build-display'
import { fetchBuildCommit } from '../../server/builds'

// What a build was of, in the words of its commit. A commit never changes, so each is asked once.
const SAID = new Map<string, Promise<BuildCommit | null>>()

export function commitOf(app: string, sha: string): Promise<BuildCommit | null> {
  const key = `${app} ${sha}`
  let said = SAID.get(key)
  if (said === undefined) {
    said = fetchBuildCommit({ data: { app, sha } }).catch(() => null)
    SAID.set(key, said)
    // One that could not be read is asked again the next time.
    void said.then((c) => {
      if (c === null) SAID.delete(key)
    })
  }
  return said
}

/** The commit itself; `undefined` until it is known, null when it cannot be. */
export function useCommit(app: string, sha: string | null): BuildCommit | null | undefined {
  const [commit, setCommit] = useState<BuildCommit | null>()
  useEffect(() => {
    if (sha === null) return setCommit(null)
    let here = true
    void commitOf(app, sha).then((c) => {
      if (here) setCommit(c)
    })
    return () => {
      here = false
    }
  }, [app, sha])
  return commit
}

/** Its first line. */
export function useCommitTitle(app: string, sha: string | null): string | null | undefined {
  const commit = useCommit(app, sha)
  return commit == null ? commit : (commit.message.split('\n')[0] ?? null)
}

export function CommitTitle({ app, sha }: { app: string; sha: string }) {
  const title = useCommitTitle(app, sha)
  if (title === undefined)
    return (
      <span className="inline-block h-3 w-40 max-w-full rounded bg-raised">
        <span className="sr-only">Commit {sha7(sha)}</span>
      </span>
    )
  return <>{title ?? `Commit ${sha7(sha)}`}</>
}
