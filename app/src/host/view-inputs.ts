// The native app's views whose inputs the Rust controller fills, as a tab's
// (core/bridge.ts `controllerInput`, agent daily/views.rs). The controller names
// them in `x-controller-inputs` beside `x-controller-view`, a nonce only it
// mints (its inbound header allow-list drops both); the view then leaves
// each named input at its failed-read value (`controllerInput`) and echoes
// the nonce, and the controller fills the reply before it leaves.
import { onControllerSocket, withTabInputs } from '../core/bridge'

export const viewHeader = 'x-controller-view'
const inputsHeader = 'x-controller-inputs'

/** Each view with inputs: its path under /api/v1, and the ids it may be named. */
export const viewInputs: Record<string, readonly string[]> = {
  '/api/v1/claude': ['api.claude.feeds'],
}

const nonce = /^view-[0-9a-f]{32}$/

/** Run a view, under the inputs the controller named for it; 400 on a malformed claim. */
export async function viewResponse(
  request: Request,
  run: () => Promise<Response>,
): Promise<Response> {
  const claim = request.headers.get(viewHeader)
  const listed = request.headers.get(inputsHeader)
  if (claim === null && listed === null) return run()
  if (!onControllerSocket()) return run()
  const allowed = viewInputs[new URL(request.url).pathname]
  const ids = listed?.split(',') ?? []
  if (
    claim === null ||
    !nonce.test(claim) ||
    request.method !== 'GET' ||
    allowed === undefined ||
    ids.length === 0 ||
    new Set(ids).size !== ids.length ||
    !ids.every((id) => allowed.includes(id))
  )
    return new Response(null, { status: 400, headers: { 'cache-control': 'no-store' } })
  const response = await withTabInputs(new Set(ids), run)
  if (response.status !== 200) return response
  const headers = new Headers(response.headers)
  headers.set(viewHeader, claim)
  return new Response(response.body, { status: response.status, headers })
}
