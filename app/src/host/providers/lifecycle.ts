import type { Ctx } from '../../core/ctx'

// Lemonade's lifecycle on a machine. Since wave 6.3.6 the controller runs
// it (install or update to a pinned release, start or stop, always on: the
// policy first, then the verb); what the app keeps is the one question its
// AI › Providers board asks.

/**
 * Whether the machine's agent speaks install and power, and so reports the
 * install, its process and its startup: null when it has not said hello since
 * the controller started, or the controller did not answer. An agent that
 * predates them sends a report with those fields empty, which says nothing of
 * the install; the pages must not read it as "none".
 */
export async function speaksLifecycle(
  ctx: Pick<Ctx, 'controller'>,
  id: string,
): Promise<boolean | null> {
  const detail = await ctx.controller.call('nodes.get', { id, full: false }).catch(() => null)
  const hello = detail?.hello ?? null
  return hello === null ? null : hello.capabilities.includes('providers.lifecycle')
}
