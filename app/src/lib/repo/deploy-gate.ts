import { env } from '../../host/env'

// The Apply's publication fence on the shared cluster (deploy-gate.sql's
// `apply_gate`), on the controller's socket only: the controller supplies its
// operation ID and the action, never SQL or data. The controller owns the
// deploy platform since 6.8.4 and Node writes none of it (6.8.6); this is the
// one call left, until the Apply stops fencing on PostgreSQL.
export async function applyGate(value: unknown) {
  if (
    !value ||
    typeof value !== 'object' ||
    Array.isArray(value) ||
    Object.keys(value).sort().join(',') !== 'action,generation,id,owner'
  )
    return false
  const { action, generation, id, owner } = value as Record<string, unknown>
  const expected = env.get('DAEDALUS_DEPLOY_GENERATION')
  if (
    (owner !== 'rust' && owner !== 'legacy') ||
    typeof generation !== 'string' ||
    !/^[1-9][0-9]{0,15}$/.test(generation) ||
    !Number.isSafeInteger(Number(generation)) ||
    (owner === 'legacy' ? expected !== generation : expected !== 'rust') ||
    typeof id !== 'string' ||
    !/^[0-9a-f]{16}$/.test(id) ||
    (action !== 'claim' && action !== 'check' && action !== 'finish' && action !== 'release')
  )
    return false
  const { sql } = await import('../../host/db')
  const token = `daeda1a500004000${id}`
  await sql`SELECT deploy_history.apply_gate(${owner},${generation}::bigint,${action},${token}::uuid)`
  return true
}
