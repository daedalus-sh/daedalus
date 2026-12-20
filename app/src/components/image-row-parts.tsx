import { cn } from '../lib/cn'
import type { CommitGap } from '../lib/dashboard/github'
import type { ManualRow } from '../lib/dashboard/update-rows'
import { ENGINE_REPO } from '../lib/engine'
import type { fetchUpdateNotes } from '../server/updates'
import { Changelog } from './release-notes'
import { EMPTY, FOOT, MONO, MONO_FACE, NOTE } from './tokens'
import { Chip } from './viz'

// The open half of an image row (./image-row.tsx): what a hand-moved pin says
// beside its button, and the release notes a row loads when it opens.

/**
 * What a hand-moved pin says beside (or instead of) the button: the versions
 * that move with it, what a bump takes, and where the literal is.
 *
 * An engine file links to the engine's source on GitHub. A configuration
 * file is named, not linked — that repository is the box's own, and nothing
 * here knows where (or whether) it is published.
 */
export function ManualFacts({ r }: { r: ManualRow }) {
  const parts = Object.entries(r.parts)
  const { repo, path } = r.pinnedIn
  return (
    <div className="flex flex-col gap-2">
      {parts.length > 0 && (
        <div className="flex flex-wrap items-center gap-1.5">
          {parts.map(([name, version]) => (
            <Chip key={name}>
              {name} <span className={cn(MONO, 'ml-1')}>{version}</span>
            </Chip>
          ))}
        </div>
      )}
      {r.note !== null && <p className={NOTE}>{r.note}</p>}
      <p className={NOTE}>
        pinned in {repo} ·{' '}
        {repo === 'engine' ? (
          <a
            className={MONO}
            href={`https://github.com/${ENGINE_REPO}/blob/main/${path}`}
            target="_blank"
            rel="noreferrer"
          >
            {path}
          </a>
        ) : (
          <span className={MONO}>{path}</span>
        )}
      </p>
      {r.image !== null && r.digest !== null && (
        <p className={cn(MONO_FACE, 'm-0 text-[0.72rem] text-muted-foreground')}>
          {`${r.image}@${r.digest.slice(0, 19)}…`}
        </p>
      )}
    </div>
  )
}

/** What one row has fetched, or is fetching. */
export type Notes = {
  loading: boolean
  data: Awaited<ReturnType<typeof fetchUpdateNotes>> | null
  error: string | null
}

export function NotesPanel({ notes, hasNotes }: { notes: Notes | null; hasNotes: boolean }) {
  if (!hasNotes) {
    return (
      <p className={EMPTY}>
        No release notes: nothing maps this pin to a project whose changelog we can read. The tag
        delta above is still the real answer to what a re-pull would bring. See
        <code> lib/dashboard/image-repos.ts</code> for why a guess is not offered instead.
      </p>
    )
  }

  if (notes?.error != null) {
    return (
      <p className={cn(EMPTY, 'text-danger')}>
        Could not read the release notes (close and reopen this row to retry): {notes.error}
      </p>
    )
  }

  if (notes === null || notes.data === null) {
    return <p className={EMPTY}>Reading the release notes…</p>
  }

  return (
    <>
      {notes.data.anonymous !== undefined && <p className={NOTE}>{notes.data.anonymous}</p>}
      {notes.data.repo === null && notes.data.build !== null ? (
        <LocalChangelog build={notes.data.build} />
      ) : (
        <Changelog gap={notes.data.gap} build={notes.data.build} span={12} />
      )}
    </>
  )
}

/**
 * A `local` pin's notes (the controller's, agent web/feeds/local.rs): the
 * configuration's own commits to the pin's file since its version line was
 * last set.
 */
function LocalChangelog({ build }: { build: CommitGap }) {
  const n = build.behind.length
  return (
    <Changelog
      build={build}
      span={12}
      title={n === 0 ? 'No commits since' : `${String(n)} commits since`}
      aside={<span className={NOTE}>this configuration</span>}
      foot={
        <p className={FOOT}>
          {build.running === null
            ? 'A number kept by hand, so its notes are this configuration’s own history of the file that holds it.'
            : `The commits to the pin’s file since ${build.running} (${build.builtOn ?? '?'}) set its version, oldest at the top. A number kept by hand: bump it when one of them changes what the image is.`}
        </p>
      }
    />
  )
}
