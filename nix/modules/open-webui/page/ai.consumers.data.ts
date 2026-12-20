// AI › Consumers: Open WebUI, read through its module's declared calls
// (../calls.nix): what is generating, its own update check, and the three
// registries a request uses (models, tools, knowledge), each of which can
// quietly fail to arrive. Usage is deliberately not read: the Gateway tab
// measures it per caller and model.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'ai.consumers.open-webui'

type Reach = { kind: 'model' | 'tool' | 'knowledge'; name: string; detail: string; flag: boolean }

export async function load(call: ModuleCall, meta: PageMeta) {
  const [usage, ver, models, knowledge, tools, freshness] = (await Promise.all([
    call('usage'),
    call('updates'),
    call('models'),
    call('knowledge'),
    call('tools'),
    // A third opinion beside the release gap and the app's own check, and the
    // only one about the artefact: has the `main` tag moved on from the pin.
    meta.freshness('open-webui'),
  ])) as [
    { model_ids?: string[] } | null,
    { current?: string; latest?: string } | null,
    { data?: { id?: string; name?: string }[] } | null,
    { items?: { name?: string; file_count?: number }[] } | null,
    { name?: string; meta?: { description?: string } }[] | null,
    Awaited<ReturnType<PageMeta['freshness']>>,
  ]

  const modelList = models?.data ?? []
  const toolList = tools ?? []
  const kbList = knowledge?.items ?? []

  // Models first, then tools, then knowledge: the order a request uses them.
  const reach: Reach[] = [
    ...modelList.map((m) => ({
      kind: 'model' as const,
      name: m.name ?? m.id ?? '?',
      detail: m.id ?? '?',
      flag: false,
    })),
    ...toolList.map((t) => ({
      kind: 'tool' as const,
      name: t.name ?? '?',
      detail: t.meta?.description ?? '',
      flag: false,
    })),
    ...kbList.map((k) => {
      const files = k.file_count ?? 0
      return {
        kind: 'knowledge' as const,
        name: k.name ?? '?',
        detail: `${String(files)} file${files === 1 ? '' : 's'}`,
        // A collection with nothing in it answers no question, and reports
        // no error while doing so.
        flag: files === 0,
      }
    }),
  ]

  const version = ver?.current ?? null

  // The tab's payload holds each consumer under its own key.
  return {
    openWebui: {
      url: meta.base('open-webui'),
      version,
      gap: meta.owned ? meta.emptyGap : await meta.gap('open-webui/open-webui', version),
      freshness,
      selfLatest: ver?.latest ?? null,
      generating: usage?.model_ids?.length ?? null,
      reach,
      counts: { models: modelList.length, tools: toolList.length, knowledge: kbList.length },
      // The admin endpoints share one key, so one refusal is the key. Tested on
      // tools: /api/models answers any authenticated caller.
      note:
        tools === null
          ? 'Open WebUI refused the admin API. It needs a key from Account → API Keys, in ' +
            'stacks/daedalus/service-keys.sops as OPENWEBUI_KEY.'
          : null,
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
