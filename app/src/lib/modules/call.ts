import type { Ctx } from '../../core/ctx'
import { ControllerError } from '../../host/controller/wire'

// A call its module declares for its own page (D19, `fleet.daedalus.calls`
// in the module's nix): the controller hands it to the modules reader, which
// makes the GET with the key it holds and answers with the call's declared
// fields alone (agent/queries/src/service/calls.rs). A page's `data.ts` reads
// its service through these, never with a fetch and a key of its own.
//
// Null when the service did not answer, its key is missing or the reader is
// not there: the page reads it as it reads a fetch that failed. A call that
// is not declared, or whose inputs are not of their declared kind, is a
// mistake in the page and throws.

/** The reader's own wait on a service is ten seconds; a sign-in comes first. */
const WAIT_MS = 12_000

/**
 * Calls in flight at once. The modules reader serves four connections and
 * drops the fifth unanswered (agent/edge/src/listener.rs), and each call is
 * its own connection: a tab whose pages ask for eight at once got null for
 * whichever came after the first four. The rest wait their turn here.
 */
export const IN_FLIGHT = 4

let running = 0
const waiting: (() => void)[] = []

async function slot<T>(work: () => Promise<T>): Promise<T> {
  if (running >= IN_FLIGHT) await new Promise<void>((go) => waiting.push(go))
  else running += 1
  try {
    return await work()
  } finally {
    // The slot passes straight to the next in line, or is given back.
    const next = waiting.shift()
    if (next === undefined) running -= 1
    else next()
  }
}

export async function moduleCall(
  ctx: Pick<Ctx, 'controller'>,
  module: string,
  call: string,
  inputs: Record<string, string> = {},
): Promise<unknown> {
  try {
    const { value } = await slot(() =>
      ctx.controller.call('modules.call', { module, call, inputs }, { waitMs: WAIT_MS }),
    )
    return value
  } catch (e) {
    if (e instanceof ControllerError && e.code === 'bad_request') throw e
    return null
  }
}
