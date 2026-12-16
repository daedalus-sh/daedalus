import { provenByProxy } from './auth'
import { authorize } from './authz'
import { onControllerSocket, publicOperation } from './bridge'
import { legacy } from './legacy.gen'
import { originOf } from './session'

const headers = { 'cache-control': 'no-store' }
function reject(status: number) {
  return new Response(null, { status, headers })
}

export async function dispatch(request: Request) {
  if (!onControllerSocket()) return reject(404)
  if (!provenByProxy((name) => request.headers.get(name))) return reject(403)
  const url = new URL(request.url)
  const id = url.pathname.slice('/api/controller/'.length)
  const revision = request.headers.get('x-controller-revision')
  if (!revision || url.search) return reject(400)
  const { actor, admin } = await authorize()
  const allowed = (key: string, owner: boolean) =>
    publicOperation(key) || (actor.ok && (!owner || admin))
  if (request.method === 'GET' && id === 'bootstrap') {
    const ids = Array.from(legacy)
      .filter(([key, row]) => allowed(key, row.admin))
      .map(([key]) => key)
    return Response.json({ version: 1, revision, allowed: ids, signedIn: actor.ok }, { headers })
  }
  const row = legacy.get(id)
  if (!row || request.method !== 'POST') return reject(404)
  if (!allowed(id, row.admin)) return reject(actor.ok ? 403 : 401)
  if (request.headers.get('origin') !== originOf(request)) return reject(403)
  if (request.headers.get('content-type') !== 'application/json') return reject(415)
  const body = await request.json().catch(() => null)
  if (!body || body.id !== id || typeof body.requestId !== 'string') return reject(400)
  if (body.version !== 1 || body.revision !== revision) return reject(412)
  try {
    // Invoke the SSR function with the same request context, validator,
    // audit and admin middleware as the original route.
    const value = await row.call({ data: body.input } as never)
    return Response.json(
      { version: 1, requestId: body.requestId, value: value ?? null },
      { headers },
    )
  } catch {
    return reject(500)
  }
}
