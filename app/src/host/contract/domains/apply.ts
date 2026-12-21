import { join } from 'node:path'
import { literal, obj, optional } from '../../../lib/contract/decode'
import { env } from '../../env'
import { readSnapshot } from '../snapshot'

// /export/apply.json — who plans and starts an Apply (nix/stacks/daedalus/
// daedalus-site.nix). Since 6.5.6 always `rust`, with the writer `core`;
// `node` and `legacy` are what a generation older than this domain reads as.
//
// `rust` (wave 6.5.4): the controller's `apply.*`. The doors keep their own
// answers' shapes and ask the controller for the preview, the desired site
// document and the run; the controller reads what this app still owns (the
// registry) through one read (host/apply-inputs.ts). A generation older than
// this domain is `node`.
//
// `modules.writer` (wave 6.5.5): `core` when
// the controller's Apply writes the module keys (switches, rosters, hidden
// projects, labels, reach) to modules.json and network.json, so site.json no
// longer holds them and this app renders it without the member. Absent is
// `legacy`.

export type ApplyOwner = 'node' | 'rust'

export type ModulesWriter = 'legacy' | 'core'

export type ApplyExport = { owner: ApplyOwner; modulesWriter: ModulesWriter }

const shape = obj({
  owner: optional(literal('node', 'rust'), 'node'),
  modules: optional(obj({ writer: optional(literal('legacy', 'core'), 'legacy' as const) }), {
    writer: 'legacy' as const,
  }),
})

const FALLBACK = { owner: 'node', modules: { writer: 'legacy' } } as const

export async function applyExport(): Promise<ApplyExport> {
  const r = await readSnapshot({
    path: join(env.get('EXPORT_DIR'), 'apply.json'),
    decoder: shape,
    fallback: FALLBACK,
    acceptVersions: [1],
  })
  return { owner: r.data.owner, modulesWriter: r.data.modules.writer }
}

/** Whether the controller plans and starts the Apply. */
export async function applyByController(): Promise<boolean> {
  return (await applyExport()).owner === 'rust'
}

/** Whether site.json holds the module keys (no longer, from wave 6.5.5's switch). */
export async function moduleKeysInSite(): Promise<boolean> {
  return (await applyExport()).modulesWriter === 'legacy'
}
