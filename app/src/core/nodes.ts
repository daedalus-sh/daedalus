import type { Command, CommandOk } from '../host/controller/generated'
import { isLightOs, lightKind } from '../lib/agent/light'
import { nodeById } from '../lib/repo/nodes'
import type { Result } from '../lib/result'
import type { Ctx } from './ctx'

// What the app still does around a machine. Since wave 6.3.6 the controller
// makes the decisions, keeps the rows and does what follows them (the DHCP
// lines, the desired set, the gateway, the runner release), and keeps each
// machine's last-known facts itself (agent/src/service/machines_owner/
// tail.rs). The app sends a command to a machine, and nothing more.

/**
 * One instruction to one machine, through the controller: what the Machines
 * page's buttons and the native app's API both send. A phone or tablet takes
 * none: it runs no updater of ours and no Claude.
 */
export async function sendNodeCommand(
  ctx: Pick<Ctx, 'controller'>,
  id: string,
  command: Command,
): Promise<Result<CommandOk>> {
  const n = await nodeById(id)
  if (n === undefined) return { ok: false, reason: 'No such machine.' }
  if (isLightOs(n.os)) {
    return { ok: false, reason: `An ${lightKind(n.os)} takes no commands from the box.` }
  }
  return { ok: true, value: await ctx.controller.call('nodes.command', { id, command }) }
}
