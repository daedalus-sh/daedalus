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

export async function moduleCall(
  ctx: Pick<Ctx, 'controller'>,
  module: string,
  call: string,
  inputs: Record<string, string> = {},
): Promise<unknown> {
  try {
    const { value } = await ctx.controller.call(
      'modules.call',
      { module, call, inputs },
      { waitMs: WAIT_MS },
    )
    return value
  } catch (e) {
    if (e instanceof ControllerError && e.code === 'bad_request') throw e
    return null
  }
}
