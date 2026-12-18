import type { RootAnswer } from '../host/root'
import {
  arrayOf,
  asValidator,
  bool,
  is,
  nullable,
  obj,
  optional,
  str,
  withMessage,
} from '../lib/contract/decode'
import { moduleIdField } from '../lib/contract/fields'
import type { ModuleManifest } from '../lib/modules/manifest'
import { MODULES, resolveModuleTab } from '../lib/modules/registry'
import { adminFn, readFn } from './fn'

// The server functions behind the module pages.
//
// One module and one tab per request: loading every tab and letting the
// client pick would call every upstream of the module to render the one tab
// on screen. The manifest registry is client-safe and imported statically;
// the loaders are behind `await import`, like every value the seam reaches.

/** What one boards request answers: the module it is for, and its resolved tab's data — or `off` (host/modules.ts). */
export type ModulePayload = {
  kind: string
  data: { tab: string }
  off?: true
  /** The modules whose pages ran: the browser draws those alone. */
  pages?: string[]
}

export const fetchModuleBoards = readFn
  .validator(
    asValidator(
      withMessage(
        obj({ module: moduleIdField, tab: withMessage(str, 'expected a tab') }),
        'expected a module',
      ),
    ),
  )
  .handler(async ({ data, context }): Promise<ModulePayload> => {
    const { loadModule } = await import('../host/modules')
    return loadModule(data.module, resolveModuleTab(data.module, data.tab), await context.ctx())
  })

/**
 * The modules the rail should offer, with the tabs each one still has.
 *
 * A tab fronts nix modules (`TabSpec.nix`); when the box has every one of
 * them disabled the tab is not offered, and a module with no tabs left leaves
 * the rail. The decision is the server's because it reads the box's export —
 * the browser only ever sees the outcome. Until the export exists every
 * module is active, so this is a no-op on a box that has not published it.
 *
 * A branded tab is named here too (`TabSpec.brand`): Email's relay tab after
 * the provider `/export/site.json` says the relay belongs to.
 */
export const fetchActiveModules = readFn.handler(async ({ context }): Promise<ModuleManifest[]> => {
  const [{ activeModules }, { siteMail }, { relayProvider }] = await Promise.all([
    import('../lib/modules/active'),
    import('../host/contract/domains/site'),
    import('../lib/mail-providers'),
  ])
  const [ctx, mail] = await Promise.all([context.ctx(), siteMail()])
  return activeModules(MODULES, ctx.modules.state, {
    'mail-relay': relayProvider(mail?.smtpHost),
  })
})

/**
 * The rail's pages by category, on or off, with the modules that front each
 * (`modules.tabs`, lib/modules/faces.ts). Read from the host's faces export
 * the way the controller reads it, so the page Node renders first draws the
 * rail the controller answers. A server with no export (a dev server off the
 * box) answers from the UI's own tab lists.
 */
export const fetchModuleTabs = readFn.handler(async ({ context }) => {
  const { facesTabs, legacyTabs } = await import('../lib/modules/faces')
  const { readFile } = await import('node:fs/promises')
  const ctx = await context.ctx()
  let raw: string
  try {
    raw = await readFile(ctx.exportPath('faces.json'), 'utf8')
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code === 'ENOENT')
      return legacyTabs(MODULES, ctx.modules.state)
    throw e
  }
  return facesTabs(JSON.parse(raw))
})

/* ── the generic module page and named actions (6.6.2) ────────────────── */

// A manifest's ids (nix/lib/manifest/default.nix `id`): a module, a page, a
// category or an action, never a path or a unit.
const declaredId = withMessage(
  is(
    (v): v is string =>
      typeof v === 'string' && v.length <= 64 && /^[a-zA-Z0-9][a-zA-Z0-9_-]*$/.test(v),
    'an id',
  ),
  'expected an id',
)

/** A setting's value as the manifest types it (`boolean`, `integer`, `string`, `enum`, `stringList`, `duration`). */
export type SettingValue = string | number | boolean | string[] | null

/** What a generic page shows (nix/lib/manifest/faces.nix `subject`). */
export type ModuleSubject = {
  name: string
  icon: string
  runs: string[]
  services: { name: string; host: string; healthPath: string | null }[]
  units: string[]
  /** A setting's value on this host; null for a path or a reference, never sent. */
  settings: Record<string, { label: string; type: string; value: SettingValue }>
  setup: string[]
}

/** A generic page, as the controller answers it (module_page.rs). */
export type ModulePage = {
  module: string
  /** False for a module switched off: the page offers its switch, and no action. */
  enabled: boolean
  subject: ModuleSubject
  /** Its named actions, by name and label, on a module that is on. */
  actions: { name: string; label: string }[]
}

/**
 * A generic page's subject, from the modules' manifests. Only the controller
 * reads those (agent/src/service/web/module_page.rs): here there is none,
 * and none is offered, since the rail Node answers has no generic page.
 */
export const fetchModulePage = readFn
  .validator(
    asValidator(
      withMessage(obj({ category: declaredId, page: declaredId }), 'expected { category, page }'),
    ),
  )
  .handler(async (): Promise<ModulePage | null> => null)

/** Each named probe's last three minutes (lib/dashboard/health.ts): up, down, or never seen. */
export const fetchProbeHealth = readFn
  .validator(
    asValidator(withMessage(obj({ probes: arrayOf(declaredId) }), 'expected { probes: [id] }')),
  )
  .handler(async ({ data, context }) => {
    const { loadHealth } = await import('../lib/dashboard/health')
    const h = await loadHealth(await context.ctx())
    const seen = new Map(h.probes.map((p) => [p.name, p.healthy]))
    return Object.fromEntries(
      data.probes.map((name) => [name, h.unavailable ? null : (seen.get(name) ?? null)]),
    ) as Record<string, boolean | null>
  })

/** What a named action would do, and the binding its click must bring back. */
export type ActionPreview = {
  module: string
  action: string
  label: string
  confirm: string
  binding: string
}

const actionRef = withMessage(
  obj({ module: declaredId, action: declaredId }),
  'expected { module, action }',
)

/**
 * A module's named action as its manifest declares it. The controller reads
 * the manifests (module_page.rs); here there are none, so nothing is offered
 * and a page keeps its own control.
 */
export const previewModuleAction = readFn
  .validator(asValidator(actionRef))
  .handler(async (): Promise<ActionPreview | null> => null)

/**
 * Run a named action: the controller recomputes the binding from the
 * manifests it reads at that moment and refuses any change since the
 * preview. Node has no manifests to check it against, so it refuses.
 */
export const runModuleAction = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({
          module: declaredId,
          action: declaredId,
          binding: withMessage(
            is((v): v is string => typeof v === 'string' && /^[0-9a-f]{64}$/.test(v), 'a binding'),
            'expected a binding',
          ),
        }),
        'expected { module, action, binding }',
      ),
    ),
  )
  .handler(
    async (): Promise<RootAnswer> => ({
      outcome: 'refused',
      detail: 'Named actions run on the controller.',
    }),
  )

/* ── switching a module off, and on ───────────────────────────────────── */

/** Every switch the box declares, with what a move would take (core/site/switches.ts). */
export const fetchModuleSwitches = readFn.handler(async ({ context }) => {
  const { moduleSwitches } = await import('../core/site/switches')
  return moduleSwitches(await context.ctx())
})

/** The switches a page's tab fronts, by nix module id. */
export const fetchModuleSwitchFn = readFn
  .validator(asValidator(withMessage(obj({ ids: arrayOf(str) }), 'expected { ids: string[] }')))
  .handler(async ({ data, context }) => {
    const { moduleSwitches } = await import('../core/site/switches')
    const all = await moduleSwitches(await context.ctx())
    return all.filter((m) => data.ids.includes(m.id))
  })

export const setModuleEnabledFn = adminFn
  .validator(asValidator(withMessage(obj({ id: str, enabled: bool }), 'expected { id, enabled }')))
  .handler(async ({ data, context }) => {
    const { setModuleEnabled } = await import('../core/site/switches')
    return setModuleEnabled(await context.ctx(), data.id, data.enabled)
  })

/** An absent field is `undefined` — "leave it" — and null clears the override. */
const webPatch = withMessage(
  obj({
    id: str,
    name: str,
    label: withMessage(
      optional<string | null | undefined>(nullable(str), undefined),
      'label must be text or null',
    ),
    public: withMessage(
      optional<boolean | null | undefined>(nullable(bool), undefined),
      'public must be true, false or null',
    ),
  }),
  'expected { id, name, label?, public? }',
)

export const setModuleWebFn = adminFn
  .validator(asValidator(webPatch))
  .handler(async ({ data, context }) => {
    const { setModuleWeb } = await import('../core/site/switches')
    const { id, name, ...patch } = data
    return setModuleWeb(await context.ctx(), id, name, patch)
  })
