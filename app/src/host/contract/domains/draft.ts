import { join } from 'node:path'
import { literal, obj, optional } from '../../../lib/contract/decode'
import { env } from '../../env'
import { readSnapshot } from '../snapshot'

// /export/draft.json — where the site draft lives (nix/stacks/daedalus/
// daedalus-site.nix, `fleet.daedalus.siteDraft`).
//
// `settings`: the app's `site.draft` setting, as before Daedalus 1.0.
// `store` (wave 6.5.3): the controller's store, behind `site.draft.*`; the
// app moves an existing draft there on its first read (core/site/draft-store.ts)
// and back again when the host asks for `settings`. A generation older than
// this domain is `settings`.

export type DraftOwnerWanted = 'settings' | 'store'

export type DraftExport = { owner: DraftOwnerWanted }

const FALLBACK: DraftExport = { owner: 'settings' }

const shape = obj({ owner: optional(literal('settings', 'store'), 'settings') })

export async function draftExport(): Promise<DraftExport> {
  const r = await readSnapshot({
    path: join(env.get('EXPORT_DIR'), 'draft.json'),
    decoder: shape,
    fallback: FALLBACK,
    acceptVersions: [1],
  })
  return r.data
}
