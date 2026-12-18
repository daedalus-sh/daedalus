import { join } from 'node:path'
import { literal, obj, optional } from '../../../lib/contract/decode'
import { env } from '../../env'
import { readSnapshot } from '../snapshot'

// /export/updates.json — where the update queue lives (nix/stacks/daedalus/
// updates-plan.nix, `fleet.daedalus.updatesQueue`).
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

export async function updatesExport(): Promise<UpdatesExport> {
  const r = await readSnapshot({
    path: join(env.get('EXPORT_DIR'), 'updates.json'),
    decoder: shape,
    fallback: FALLBACK,
    acceptVersions: [1],
  })
  return r.data
}
