// Only entered after the existing token gate. One named operation may
// claim a request. The private challenge is minted by the Rust controller
// and never accepted from the ingress header allowlist.
import { AsyncLocalStorage } from 'node:async_hooks'
import { createHash } from 'node:crypto'
import { onControllerSocket } from '../core/bridge'

type Input =
  | { op: 'logs.search'; container: string; text: string; hours: number; limit: number }
  | { op: 'errors.summary'; hours: number; reset: string }
type Claim = { flags: string; input?: Input }
const claims = new AsyncLocalStorage<Claim>()
export const challengeHeader = 'x-controller-log-challenge'
export const grantHeader = 'x-controller-log-grant'
const challenge = /^[a-f0-9]{32}$/

export function diagnosticClaim(input: Input): boolean {
  const c = claims.getStore()
  if (!c?.flags.includes(input.op === 'logs.search' ? 's' : 'e')) return false
  if (c.input) throw new Error('Duplicate diagnostic claim')
  c.input = input
  return true
}

export function principal(door: 'mcp' | 'phone', id: string, scope: string): string {
  return createHash('sha256')
    .update(JSON.stringify([door, id, scope]))
    .digest('hex')
}

// A second authentication runs after the data read. No dispatch, body
// handling, token stamp or side effects on a confirmation.
export function confirmation(request: Request, actor: string): Response | undefined {
  if (!onControllerSocket()) return
  const nonce = request.headers.get('x-controller-log-confirm')
  if (nonce === null) return
  if (!challenge.test(nonce)) return new Response(null, { status: 400 })
  return new Response(null, {
    status: 204,
    headers: { [grantHeader]: `${nonce}.${actor}`, 'cache-control': 'no-store' },
  })
}
export async function diagnosticResponse(
  request: Request,
  actor: string,
  run: () => Promise<Response>,
): Promise<Response> {
  if (!onControllerSocket()) return run()
  const [flags, nonce, extra] = (request.headers.get(challengeHeader) ?? '').split('-')
  if (
    !flags ||
    !['s', 'e', 'se'].includes(flags) ||
    !nonce ||
    !challenge.test(nonce) ||
    extra !== undefined
  )
    return run()
  const claim: Claim = { flags }
  const response = await claims.run(claim, run)
  if (!claim.input || response.status !== 200) return response
  const value = Buffer.from(JSON.stringify({ nonce, actor, input: claim.input })).toString(
    'base64url',
  )
  if (value.length > 4096) throw new Error('Oversized diagnostic request')
  const headers = new Headers(response.headers)
  headers.set(grantHeader, value)
  return new Response(response.body, { status: response.status, headers })
}
