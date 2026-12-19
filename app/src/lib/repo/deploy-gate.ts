import { createHash, randomUUID } from 'node:crypto'
import { env } from '../../host/env'

// Unconfigured installations have no transfer tables. Once staged, only
// this exact process generation may enter. A gate read failure is a refusal.
export class DeployPaused extends Error {
  constructor() {
    super('Deployment ownership is paused or unavailable.')
  }
}

export class DeployUncertain extends Error {
  constructor() {
    super('Deployment acknowledgement lost. Inspect the recorded operation before retrying.')
  }
}

export async function deployAction<T>(
  kind: string,
  work: () => Promise<T>,
  acknowledged?: (result: T) => boolean,
): Promise<T> {
  const generation = env.get('DAEDALUS_DEPLOY_GENERATION')
  if (generation === undefined) return work()
  if (!/^[1-9][0-9]{0,15}$/.test(generation) || !Number.isSafeInteger(Number(generation)))
    throw new DeployPaused()
  const id = randomUUID()
  const { sql } = await import('../../host/db')
  try {
    await sql`SELECT deploy_history.enter_node(${generation}::bigint,${kind},${id}::uuid)`
  } catch {
    throw new DeployPaused()
  }
  // Do not keep a DB transaction open across network calls. A successful
  // detached start is drained by observed host state. If dispatch loses its
  // answer, its own effect record remains until explicit reconciliation.
  let settled = acknowledged === undefined
  try {
    const result = await work()
    settled = acknowledged?.(result) ?? true
    if (!settled) throw new DeployUncertain()
    return result
  } catch (error) {
    if (!settled) throw new DeployUncertain()
    throw error
  } finally {
    if (settled) {
      try {
        await sql`SELECT deploy_history.exit_node(${generation}::bigint,${kind},${id}::uuid)`
      } catch {
        // An uncertain release must not cause the caller to retry completed
        // work. The persistent record, if any, still prevents transfer.
        console.warn('[deploy] activity release unconfirmed; inspect the transfer gate')
      }
    }
  }
}

export function deployWriter<A extends unknown[], T>(
  kind: string,
  work: (...args: A) => Promise<T>,
) {
  return (...args: A) => deployAction(kind, () => work(...args))
}

export function deployEffect<T>(
  kind: string,
  work: () => Promise<T>,
  confirmed: (result: T) => boolean = () => true,
  resource?: string,
) {
  const suffix =
    resource === undefined
      ? ''
      : `.${createHash('sha256').update(resource).digest('hex').slice(0, 32)}`
  return deployAction(`effect.${kind}${suffix}`, work, confirmed)
}

// Controller socket only. A claim survives both a detached start and a lost
// reply. The controller supplies its operation ID, never arbitrary SQL or data.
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
