import { isRecord } from '../lib/is-record'
import { authorize } from './authz'
import {
  directMetricSelection,
  directTabs,
  metricSelection,
  onControllerSocket,
  publicOperation,
  tabInputSelection,
  withMetricInputs,
  withTabInputs,
} from './bridge'
import { legacy } from './legacy.gen'
import { verdictOf } from './request-gate'
import { originOf } from './session'
import { selectStatus, withStatusInputs } from './status-inputs'

const headers = { 'cache-control': 'no-store' }
function reject(status: number) {
  return new Response(null, { status, headers })
}

const ownProfile = (id: string) => id === 'profile.profile' || id === 'profile.account'

export async function dispatch(request: Request) {
  if (!onControllerSocket()) return reject(404)
  const source = verdictOf(request)
  const reader = source === 'reader' && request.method === 'GET'
  if (!reader && source !== 'proxied') return reject(403)
  const url = new URL(request.url)
  const id = url.pathname.slice('/api/controller/'.length)
  const revision = request.headers.get('x-controller-revision')
  const challenge = request.headers.get('x-controller-daily')
  // The tab inputs the controller fills (core/bridge.ts, tabInputs): only
  // ever beside a challenge.
  const listed = request.headers.get('x-controller-inputs')
  // The controller serves this operation itself (`rust` in site/dispatch.json)
  // and asks only for the verdict: every check below runs as it always does,
  // and a request that passes them is answered 204, echoing this nonce, with
  // the handler never called. Only the controller can set it on this socket.
  const authorizeOnly = request.headers.get('x-controller-authorize-only')
  if (!revision || url.search || (listed !== null && challenge === null)) return reject(400)
  if (authorizeOnly !== null && (!/^[0-9a-f]{32}$/.test(authorizeOnly) || challenge !== null))
    return reject(400)
  // The automation channel has no user identity. Its GETs can never call
  // an adminFn (even a read) or a publicFn (even logout).
  if (reader) {
    if (id === 'bootstrap') {
      if (authorizeOnly !== null) return reject(400)
      const ids = Array.from(legacy)
        .filter(([, row]) => row.read)
        .map(([key]) => key)
      return Response.json({ version: 1, revision, allowed: ids }, { headers })
    }
    const row = legacy.get(id)
    if (!row?.read) return reject(403)
    const encoded = request.headers.get('x-controller-read')
    if (!encoded || encoded.length > 8192) return reject(400)
    try {
      return invoke(
        id,
        row,
        revision,
        JSON.parse(Buffer.from(encoded, 'base64').toString('utf8')),
        challenge,
        listed,
        null,
        authorizeOnly,
      )
    } catch {
      return reject(400)
    }
  }
  // Resolve the current actor after reading the request. A previous bootstrap
  // (or a client-supplied role) cannot authorize a subsequent invocation.
  const body = request.method === 'POST' ? await request.json().catch(() => null) : null
  const { actor, admin, role } = await authorize()
  const allowed = (key: string, owner: boolean) =>
    publicOperation(key) ||
    (actor.ok && (admin || (!owner && role === 'member' && ownProfile(key))))
  if (request.method === 'GET' && id === 'bootstrap') {
    if (authorizeOnly !== null) return reject(400)
    // Only the controller can supply this header on its private socket.
    const check = request.headers.get('x-controller-viewer')
    if (check !== null) {
      if (!actor.ok || !admin || !/^[0-9a-f]{32}$/.test(check)) return reject(403)
      return Response.json({ check, owner: actor.value }, { headers })
    }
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
  // Rust supplies the minimum role. This check is independent of grants,
  // so a mismatched controller and legacy bridge fail closed.
  const required = publicOperation(id) ? 'signin' : ownProfile(id) ? 'self' : 'owner'
  if (request.headers.get('x-controller-required') !== required) return reject(403)
  return invoke(
    id,
    row,
    revision,
    body,
    challenge,
    listed,
    actor.ok ? actor.value : null,
    authorizeOnly,
  )
}
async function invoke(
  id: string,
  row: { call: (options: never) => Promise<unknown> },
  revision: string,
  body: unknown,
  challenge: string | null,
  listed: string | null,
  owner: string | null,
  authorizeOnly: string | null,
) {
  if (!isRecord(body) || body.id !== id || typeof body.requestId !== 'string') return reject(400)
  if (body.version !== 1 || body.revision !== revision) return reject(412)
  // Granted, for this request alone: the controller keeps no grant. The
  // actor goes with it, for the writes the controller records under it
  // (the machines it owns from 6.3.4), URI-encoded as a header must be.
  if (authorizeOnly !== null)
    return new Response(null, {
      status: 204,
      headers: {
        ...headers,
        'x-controller-authorize-only': authorizeOnly,
        ...(owner === null ? {} : { 'x-controller-actor': encodeURIComponent(owner) }),
      },
    })
  try {
    // Invoke the SSR function with the same request context, validator,
    // audit and admin middleware as the original route.
    const call = () => row.call({ data: body.input } as never)
    if (challenge !== null) {
      const status = selectStatus(id, body.input, challenge)
      let value: unknown
      if (status) {
        if (listed !== null) return reject(403)
        value = await withStatusInputs(status, call)
      } else {
        const selection =
          id === 'tab.read' && isRecord(body.input) && Object.keys(body.input).length === 2
            ? metricSelection(challenge, body.input.module, body.input.tab)
            : directMetricSelection(id, body.input, challenge)
        if (!selection) return reject(403)
        const tab =
          id === 'tab.read' && isRecord(body.input) && Object.keys(body.input).length === 2
            ? body.input
            : Object.hasOwn(directTabs, id) && (body.input === null || body.input === undefined)
              ? directTabs[id]
              : undefined
        const ids =
          listed === null || tab === undefined
            ? undefined
            : tabInputSelection(listed, tab.module, tab.tab)
        if ((listed !== null && !ids) || (selection === 'inputs' && !ids)) return reject(403)
        const run = ids ? () => withTabInputs(ids, call) : call
        value = await withMetricInputs(selection, run)
      }
      if (owner !== null) {
        const current = await authorize()
        if (!current.actor.ok || !current.admin || current.actor.value !== owner) return reject(403)
      }
      return Response.json(
        { version: 1, requestId: body.requestId, value },
        { headers: { ...headers, 'x-controller-daily': challenge } },
      )
    }
    const value = await call()
    return Response.json(
      { version: 1, requestId: body.requestId, value: value ?? null },
      { headers },
    )
  } catch {
    return reject(500)
  }
}
