import type { Ctx } from '../../../core/ctx'
import { registeredApps } from '../../../host/registered-apps'

// The Consumers tab: what calls the gateway. The apps that hold a gateway key
// are a list, since their pages are their own; a service a module of the box
// brings (a chat front end, a workflow runner) is that module's page, drawn
// under the list from the same payload (D19).

export type ConsumersData = {
  apps: { name: string }[]
  /** Callers that are a page of this module rather than an app: Hermes Agent today. */
  agents: { name: string; tab: string; credential: string }[]
}

export async function loadConsumers(ctx: Ctx): Promise<ConsumersData> {
  const apps = await registeredApps().catch(() => [])
  return {
    apps: apps.filter((a) => a.litellm).map((a) => ({ name: a.name })),
    // Its key is a virtual key aliased by its own id (see the Hermes Agent tab
    // for what it may reach), not an injected variable like the apps'.
    agents: ctx.modules.enabled('hermes-agent')
      ? [{ name: 'Hermes Agent', tab: 'hermes-agent', credential: 'virtual key hermes-agent' }]
      : [],
  }
}
