// AI › Consumers: Open WebUI. What is generating, its own update check and
// the three registries a request uses (models, tools, knowledge), each of
// which can quietly fail to arrive, are the controller's
// (`ai.consumers.open-webui`: the modules reader, through the module's
// declared calls in ../calls.nix): it fills each field this leaves as an
// unanswered read leaves it, the key's note included. 6.1.6 removed the
// page's reads. Usage is deliberately not read: the Gateway tab measures it
// per caller and model.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'ai.consumers.open-webui'

type Reach = { kind: 'model' | 'tool' | 'knowledge'; name: string; detail: string; flag: boolean }

export async function load(_call: ModuleCall, meta: PageMeta) {
  // The tab's payload holds each consumer under its own key.
  return {
    openWebui: {
      url: meta.base('open-webui'),
      version: null as string | null,
      gap: meta.emptyGap,
      // A third opinion beside the release gap and the app's own check, and
      // the only one about the artefact: has the `main` tag moved on from the
      // pin.
      freshness: await meta.freshness('open-webui'),
      selfLatest: null as string | null,
      generating: null as number | null,
      reach: [] as Reach[],
      counts: { models: 0, tools: 0, knowledge: 0 },
      note: null as string | null,
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
