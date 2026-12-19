import { readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import {
  absent,
  bool,
  decode,
  int,
  literal,
  obj,
  optional,
  recordOf,
  str,
} from '../../../lib/contract/decode'
import type { GroupFacts } from '../../../lib/dashboard/service-groups'
import { env } from '../../env'
import { readSnapshot } from '../snapshot'

// /export/updates.json — where the update queue lives (nix/stacks/daedalus/
// updates-plan.nix, `fleet.daedalus.updatesQueue`), and how each module's
// pins are grouped (nix/lib/manifest/selection.nix, from the modules' own
// `name`, `icon` and `updates`).
//
// `settings`: the app's `updates.queue` setting, as before Daedalus 1.0.
// `store` (wave 6.7.3): the controller's store, behind `updates.queue.*`; the
// app moves its queue there on its first read (core/update-queue.ts) and back
// again when the host asks for `settings`. A generation older than this
// domain is `settings`.

export type QueueOwnerWanted = 'settings' | 'store'

export type UpdatesExport = { queue: QueueOwnerWanted }

const FALLBACK: UpdatesExport = { queue: 'settings' }

const shape = obj({ queue: optional(literal('settings', 'store'), 'settings') })

const path = () => join(env.get('EXPORT_DIR'), 'updates.json')

export async function updatesExport(): Promise<UpdatesExport> {
  const r = await readSnapshot({
    path: path(),
    decoder: shape,
    fallback: FALLBACK,
    acceptVersions: [1],
  })
  return r.data
}

// Read apart from the queue, so a grouping the app cannot read never moves
// where the queue lives. A generation older than `groups` groups by the
// engine's own table alone.
const groups = obj({
  groups: optional(recordOf(obj({ label: str, icon: str, with: absent(str) })), {}),
})

/** Module id → how System › Updates titles, draws and folds its group. */
export async function updateGroups(): Promise<Record<string, GroupFacts>> {
  const r = await readSnapshot({
    path: path(),
    decoder: groups,
    fallback: { groups: {} },
    acceptVersions: [1],
  })
  return r.data.groups
}

/**
 * A release binding a box's module declares beside itself (module.json
 * `updates.releases`, exported by nix/lib/manifest/selection.nix). The same
 * record as the engine's own `feeds.json`, with the tag prefix in place of a
 * named format, and `container` for a binding that is the notes of the pinned
 * container of that name rather than a service's.
 */
export type ReleaseBinding = {
  repo: string
  tagPrefix?: string | undefined
  container?: boolean | undefined
  sameMajor?: boolean | undefined
  notesWhenUnknown?: boolean | undefined
  branch?: string | undefined
  kind?: string | undefined
}

const releaseShape = obj({
  releases: optional(
    recordOf(
      obj({
        repo: str,
        tagPrefix: absent(str),
        container: absent(bool),
        sameMajor: absent(bool),
        notesWhenUnknown: absent(bool),
        branch: absent(str),
        kind: absent(str),
        pageSize: absent(int),
      }),
    ),
    {},
  ),
})

let releasesRead: { at: number; value: Record<string, ReleaseBinding> } | null = null

/**
 * The box's module-declared release bindings by id. Synchronous, because the
 * release tables they join are (lib/dashboard/image-repos.ts), and read again
 * only when the file changes. None where the box exports no table, or one
 * from a generation older than `releases`; a malformed one is none too, and
 * says so once in the log.
 */
export function boxReleases(): Record<string, ReleaseBinding> {
  try {
    const p = path()
    const at = statSync(p).mtimeMs
    if (releasesRead?.at === at) return releasesRead.value
    const doc = JSON.parse(readFileSync(p, 'utf8')) as { data?: unknown }
    const value = decode(releaseShape, doc.data ?? doc).releases
    releasesRead = { at, value }
    return value
  } catch (e) {
    if (!(e instanceof Error && 'code' in e && e.code === 'ENOENT') && releasesRead === null) {
      console.warn(`updates.json releases unreadable: ${e instanceof Error ? e.message : e}`)
    }
    releasesRead = null
    return {}
  }
}
