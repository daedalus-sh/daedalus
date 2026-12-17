import { join } from 'node:path'
import { is, literal, nullable, obj, optional, str } from '../../../lib/contract/decode'
import { env } from '../../env'
import { readSnapshot } from '../snapshot'

// /export/nodes.json — who writes site/nodes.json, and the file the running
// generation was built from (nix/stacks/daedalus/daedalus-nodes.nix).
//
// `legacy`: every Apply renders the file from the nodes table and writes it.
// `core` (Daedalus 1.0 wave 6.3.3): the controller commits it on every
// policy change (host/nodes-file-sync.ts), an Apply never writes it, and the
// Apply bar compares the committed file with `built`. A generation older than
// this domain is `legacy`.

export type NodesWriter = 'legacy' | 'core'

export type NodesExport = {
  writer: NodesWriter
  /** The built file's sha256 (null: there was none) and its machines, undecoded. */
  built: { sha256: string | null; nodes: unknown[] }
}

const FALLBACK: NodesExport = { writer: 'legacy', built: { sha256: null, nodes: [] } }

const shape = obj({
  writer: optional(literal('legacy', 'core'), 'legacy'),
  built: optional(
    obj({
      sha256: nullable(str),
      nodes: optional(
        is((v): v is unknown[] => Array.isArray(v), 'an array'),
        [],
      ),
    }),
    FALLBACK.built,
  ),
})

export async function nodesExport(): Promise<NodesExport> {
  const r = await readSnapshot({
    path: join(env.get('EXPORT_DIR'), 'nodes.json'),
    decoder: shape,
    fallback: FALLBACK,
    acceptVersions: [1],
  })
  return r.data
}
