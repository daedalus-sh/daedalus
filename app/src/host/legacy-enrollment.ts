import { env } from './env'

export type Operation =
  | 'confirm'
  | 'redeem'
  | 'release'
  | 'offer'
  | 'pair'
  | 'sweep'
  | 'prune'
  | 'mint'
  | 'revoke'

export type Legacy = <T>(operation: Operation, paused: T, work: () => Promise<T>) => Promise<T>

// The host setting and the durable gate must agree. An old PostgreSQL
// snapshot alone cannot enable a writer on a host already serving Rust.
export function enrollmentOwner(): 'legacy' | 'rust' | 'paused' {
  const value = env.get('DAEDALUS_ENROLLMENT_OWNER')
  if (value === undefined || value === 'legacy' || value === 'legacy-returned') return 'legacy'
  return value === 'rust' ? 'rust' : 'paused'
}

export function enrollmentGeneration(): number {
  if (enrollmentOwner() === 'rust') return 2
  return env.get('DAEDALUS_ENROLLMENT_OWNER') === 'legacy-returned' ? 3 : 1
}

export async function checkPhone(id: string, digest: string): Promise<boolean> {
  try {
    const { makeCtx } = await import('../core/ctx')
    const ctx = await makeCtx()
    return (await ctx.controller.call('enrollment.phone', { id, digest })).allowed === true
  } catch {
    return false
  }
}
