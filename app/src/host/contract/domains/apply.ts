import { join } from 'node:path'
import { literal, obj, optional } from '../../../lib/contract/decode'
import { env } from '../../env'
import { readSnapshot } from '../snapshot'

// /export/apply.json — who plans and starts an Apply (nix/stacks/daedalus/
// daedalus-site.nix, `fleet.daedalus.applyOwner`).
//
// `node`: this app (host/apply-flow.ts), as before Daedalus 1.0.
// `rust` (wave 6.5.4): the controller's `apply.*`. The doors keep their own
// answers' shapes and ask the controller for the preview, the desired site
// document and the run; the controller reads what this app still owns (the
// registry) through one read (host/apply-inputs.ts). A generation older than
// this domain is `node`.

export type ApplyOwner = 'node' | 'rust'

export type ApplyExport = { owner: ApplyOwner }

const FALLBACK: ApplyExport = { owner: 'node' }

const shape = obj({ owner: optional(literal('node', 'rust'), 'node') })

export async function applyExport(): Promise<ApplyExport> {
  const r = await readSnapshot({
    path: join(env.get('EXPORT_DIR'), 'apply.json'),
    decoder: shape,
    fallback: FALLBACK,
    acceptVersions: [1],
  })
  return r.data
}

/** Whether the controller plans and starts the Apply. */
export async function applyByController(): Promise<boolean> {
  return (await applyExport()).owner === 'rust'
}
