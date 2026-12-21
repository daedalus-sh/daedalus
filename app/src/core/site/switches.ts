import { arrayOf, bool, nullable, obj, optional, recordOf, str } from '../../lib/contract/decode'
import type { ModuleSwitch, WebOverride } from '../../lib/module-switch'
import type { Ctx } from '../ctx'
import { siteEdit } from './index'
import { movedFiles, movedWeb } from './keys-in-force'

export { movedWeb } from './keys-in-force'

// What switching a module off from its page — and back on — would take with
// it. The switch itself is the controller's since 6.5.6
// (`modules.set_module_enabled`, `modules.set_module_web`, agent
// service/web/site/switches.rs).
//
// A stack's switch is `fleet.modules.<id>.enable`, and the only thing the
// control plane may write is site.json: `modules.enabled.<id>` becomes that
// switch on the next Apply, at a priority the host's own files yield to
// (nix/platform/site.nix). What this file adds is the judgement nix cannot make
// before an Apply: which ids exist on this box, which may never be switched,
// and what a switch takes with it — the containers, the hostnames, the rail
// entry — so the confirmation says it before the operator agrees to it.
//
// Four exports feed that. `/export/modules.json` is every switch the box
// declares with its value as built; `/export/switches.json` is the list a
// running box cannot do without and the log-stack registry, stack →
// containers; `/export/images.json` names the pinned containers, which is
// how a stack's own container (the one with the stack's name, absent from
// the log registry) is counted; and hostnames come from
// `/export/publishing.json`: a webApp whose serviceName is one of the stack's
// containers stops answering with it. The shape and the reasons are lib/module-switch.ts, client-safe.

export type { ModuleSwitch } from '../../lib/module-switch'

const switchesDecoder = obj({
  structural: optional(arrayOf(str), []),
  why: optional(recordOf(str), {}),
  stacks: optional(recordOf(arrayOf(str)), {}),
})

const imagesDecoder = obj({ pins: optional(recordOf(obj({})), {}) })

const publishingDecoder = obj({
  webApps: optional(
    recordOf(
      obj({
        hostname: str,
        serviceName: optional(nullable(str), null),
        exposeRemotely: optional(bool, false),
        aliases: optional(arrayOf(str), []),
      }),
    ),
    {},
  ),
  takenHostnames: optional(arrayOf(str), []),
  reservedLabels: optional(recordOf(str), {}),
})

const NONE: WebOverride = { label: null, public: null }

/** The label of a hostname under the base domain, or the whole hostname when it is not under it. */
function labelOf(hostname: string, domain: string): string {
  return hostname.endsWith(`.${domain}`) ? hostname.slice(0, -(domain.length + 1)) : hostname
}

/**
 * Which webApps a module publishes. By its containers — a webApp whose
 * serviceName is one of them — and by name, for the ones that dial a URL
 * (pihole, home-assistant, shelfmark) and have no serviceName to match. A
 * registry app's webApp (`app-<name>`) is never a module's: its hostname
 * and stage are the Apps page's, and are excluded by the container rule.
 */
function webAppsOf(
  id: string,
  containers: string[],
  webApps: Record<string, { serviceName: string | null }>,
): string[] {
  return Object.entries(webApps)
    .filter(
      ([name, w]) =>
        name === id ||
        (w.serviceName !== null && (containers.includes(w.serviceName) || w.serviceName === id)),
    )
    .map(([name]) => name)
    .sort()
}

export async function moduleSwitches(ctx: Ctx): Promise<ModuleSwitch[]> {
  const [running, switches, publishing, images, edit] = await Promise.all([
    ctx.snapshot({
      path: ctx.exportPath('modules.json'),
      decoder: recordOf(bool),
      fallback: {} as Record<string, boolean>,
    }),
    ctx.snapshot({
      path: ctx.exportPath('switches.json'),
      decoder: switchesDecoder,
      fallback: { structural: [], why: {}, stacks: {} },
    }),
    ctx.snapshot({
      path: ctx.exportPath('publishing.json'),
      decoder: publishingDecoder,
      fallback: { webApps: {}, takenHostnames: [], reservedLabels: {} },
    }),
    ctx.snapshot({
      path: ctx.exportPath('images.json'),
      decoder: imagesDecoder,
      fallback: { pins: {} },
    }),
    siteEdit(ctx),
  ])
  const structural = new Set(switches.data.structural)
  const enabled = edit.desired.modules.enabled
  const desiredWeb = edit.desired.modules.web
  const committedWeb = edit.committed?.modules.web ?? {}
  const moved = await movedFiles()
  const domain = ctx.site.baseDomain
  return Object.entries(running.data)
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([id, on]) => {
      const containers = [
        ...new Set([...(id in images.data.pins ? [id] : []), ...(switches.data.stacks[id] ?? [])]),
      ]
      const web = webAppsOf(id, containers, publishing.data.webApps).map((name) => {
        const w = publishing.data.webApps[name] as (typeof publishing.data.webApps)[string]
        return {
          name,
          hostname: w.hostname,
          label: labelOf(w.hostname, domain),
          public: w.exposeRemotely,
          aliases: w.aliases,
          committed:
            moved === null
              ? (committedWeb[name] ?? NONE)
              : movedWeb(moved.modules, moved.network, name),
          // A draft silent on it wants what is committed: under the
          // controller's writer, what the moved files hold, so that changing
          // one field keeps the other.
          desired:
            desiredWeb[name] ??
            (moved === null ? NONE : movedWeb(moved.modules, moved.network, name)),
        }
      })
      return {
        id,
        running: on,
        desired: enabled[id] ?? on,
        switched: id in enabled,
        structural: structural.has(id),
        why: switches.data.why[id],
        containers,
        hostnames: web.flatMap((w) => [w.hostname, ...w.aliases]),
        web,
      }
    })
}

/**
 * The log-stack registry alone, stack → containers: the one place a
 * multi-container stack names its members (System › Updates groups by it).
 */
export async function logStacks(ctx: Ctx): Promise<Record<string, string[]>> {
  const switches = await ctx.snapshot({
    path: ctx.exportPath('switches.json'),
    decoder: switchesDecoder,
    fallback: { structural: [], why: {}, stacks: {} },
  })
  return switches.data.stacks
}
