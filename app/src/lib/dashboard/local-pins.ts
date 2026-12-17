import type { ManualPin } from '../../host/contract/domains/images'
import { type LocalPinFacts, repoFacts } from '../../host/contract/domains/repo'
import type { CommitGap } from './github'
import type { UpdateNotes } from './update-rows'

// A `local` manual pin's notes: an image built from the configuration itself,
// its version a number kept by hand, so no project publishes notes for it.
// What there is to read is the configuration's own history of the file that
// holds the pin. The host reads it with git (host/repo-snapshot.sh,
// `localPins` in /repo/repo.json); the controller runs the same two commands
// itself (agent/src/service/web/feeds/local.rs), and both build the notes
// with this rule, so the answers compare at `both`:
//
//   since   the newest commit, following renames, that changed how many
//           times `version = "<v>";` occurs in the file
//   behind  the commits after it, oldest first, the newest 100, that touch
//           one pathspec: the file, its name at `since` if a rename moved it
//           since, and the pin's declared `sources` (the code the image is
//           built from)
//
// The snapshot runs every five minutes and after an Apply, so a commit to the
// file reaches this side up to five minutes after the controller's.

/** Commits listed; the host asks for one more, to know there are more. */
const SHOWN = 100

export const UNREAD = 'the configuration checkout could not be read'
export const UNASKABLE = "the pin's file or version is not one git can be asked about"
export const NOT_YET = 'the configuration checkout has not been read for this pin yet'

const empty = (note: string): CommitGap => ({ running: null, builtOn: null, behind: [], note })

/** The notes from the facts: the rule both sides share. */
export function localGap(facts: LocalPinFacts | null, path: string, version: string): CommitGap {
  if (facts === null || facts.state === 'unread') return empty(UNREAD)
  if (facts.state === 'unaskable') return empty(UNASKABLE)
  if (facts.state === 'no-since' || facts.since === null) {
    return empty(`no commit to ${path} sets its version line to "${version}"`)
  }
  return {
    running: [...facts.since.rev].slice(0, 7).join(''),
    builtOn: [...facts.since.committedAt].slice(0, 10).join(''),
    behind: facts.commits
      .slice(0, SHOWN)
      .reverse()
      .map((c) => ({
        sha: [...c.rev].slice(0, 7).join(''),
        date: [...c.committedAt].slice(0, 10).join(''),
        subject: c.subject,
        url: '',
      })),
    note:
      facts.commits.length > SHOWN
        ? `more than ${String(SHOWN)} commits since; the newest ${String(SHOWN)} are shown`
        : null,
  }
}

/**
 * The notes for a `local` pin, from the host's latest reading. A reading of
 * another file, version or set of sources (the snapshot predates the generation that moved
 * the pin), or none at all, is "not read yet" — the one answer the
 * controller, which reads git when asked, never gives.
 */
export async function localNotes(container: string, pin: ManualPin): Promise<UpdateNotes> {
  const path = pin.pinnedIn.path
  const facts = (await repoFacts()).data.localPins[container]
  const build =
    facts === undefined ||
    facts.path !== path ||
    facts.version !== pin.version ||
    facts.sources.join('\0') !== pin.sources.join('\0')
      ? empty(NOT_YET)
      : localGap(facts, path, pin.version)
  return { container, gap: null, build, repo: null }
}
