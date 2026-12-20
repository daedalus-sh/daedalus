import { isAccessWindow } from '../lib/access-window'
import type {
  AppDetailData,
  AppListData,
  AppPreflight,
  AppTabData,
  CreatedApp,
  NewAppOptions,
  OffboxDetail,
  RootAnswer,
} from '../lib/apps/replies'
import { asValidator, is, nullable, obj, optional, str, withMessage } from '../lib/contract/decode'
import {
  appNameField,
  nonEmptyStringField,
  recordField,
  secretKeyField,
  taskIdField,
} from '../lib/contract/fields'
import { controllerOwned } from '../lib/controller-owned'
import type { ExternalApp } from '../lib/external-apps'
import type { Result } from '../lib/result'
import { adminFn, readFn } from './fn'

// The RPC seam behind the Apps UI: the list page, the detail page, the create
// form and the apply bar.
//
// ── the deploy platform is the controller's (6.8.6) ───────────────────────
//
// Seventeen of these are the deploy platform's (apps, their tabs, the create
// form, secrets, tasks, deploys, off-box sites): the controller serves them
// (agent/src/service/web/deploy) and the app keeps only their request, their
// gate and their reply type (lib/controller-owned.ts, lib/apps/replies.ts).
// The rest (the registry tabs and the Apply bar) still hand their work to the
// module that owns the subject, each through its own `await import()`:
// `src/server/**` may hold no static value import of a module that needs the
// machine (server/fn.ts says why).
//
// ── why the function names and this filename cannot move ──────────────────
//
// Every server function below is an RPC endpoint whose id the client has
// baked into its bundle, and TanStack Start derives that id from the file
// path plus the variable name — base64 of `{file, export}` in dev, sha256 of
// the relative filename, the variable name and a fixed suffix in a build
// (@tanstack/start-plugin-core, start-compiler/compiler.ts). Moving one of
// these to another module, or renaming this file, silently changes its id:
// a browser tab still holding the old bundle then calls an id the server no
// longer serves. So the declarations stay put and the subjects split behind
// them.
//
// ── what a request has to prove ───────────────────────────────────────────
//
// Every validator below is a real check, not a type annotation: `.validator`
// takes `unknown` and decodes it (lib/contract/decode.ts), because the browser
// is what sends this and a `(input: { name: string }) => input` is a cast the
// request never agreed to.
// The controller re-checks what each acts on (an unknown app, a field rule),
// so what belongs here is the shape, refused with a sentence.
//
// `appNameField` is lib/hostname's `isAppName`, the same rule the create form applies: a name
// is a DNS label, a container name and a postgres role, and there is one
// definition of it.

/** The tab payload union. Re-exported so components name it from the seam. */
export type { AppTabData }

export const fetchApps = readFn.handler(
  async (): Promise<AppListData> => controllerOwned('apps.list'),
)

/**
 * The container registry tab.
 *
 * Its own entry point, and separate from the npm one, because each is a tab
 * that should render as soon as ITS upstream answers. Hostnames come from the
 * nix manifest rather than being derived from the service name — daedalus
 * sits on a private bridge (auth.isolated) and reaches both through traefik.
 */
export const fetchImagesTab = readFn.handler(async ({ context }) => {
  const { loadImages } = await import('../lib/apps/registries')
  return loadImages(await context.ctx())
})

/** The npm registry tab. See above for why it is not folded into that one. */
export const fetchPackagesTab = readFn.handler(async ({ context }) => {
  const { loadPackages } = await import('../lib/apps/registries')
  return loadPackages(await context.ctx())
})

export const fetchApp = readFn
  .validator(asValidator(withMessage(obj({ name: appNameField }), 'expected an app name')))
  .handler(async (): Promise<AppDetailData | null> => controllerOwned('apps.get'))

export const fetchAppTab = readFn
  // `tab` is only checked to be a string: the switch behind this has a
  // default, and an unknown tab is a page that renders its settings, not a bad
  // request. `accessWindow` is not so forgiving — it indexes WINDOW_SPEC and
  // builds a Loki range — so it is the union it always claimed to be.
  //
  // The fields are read in the order the refusals should come: tab, window, name.
  .validator(
    asValidator(
      withMessage(
        obj({
          tab: withMessage(str, 'expected a tab'),
          accessWindow: withMessage(
            is(isAccessWindow, 'an access window'),
            'expected an access window',
          ),
          name: appNameField,
        }),
        'expected an app tab request',
      ),
    ),
  )
  .handler(async (): Promise<AppTabData> => controllerOwned('registry.app_tab'))

export const fetchNewAppOptions = readFn.handler(
  async (): Promise<NewAppOptions> => controllerOwned('registry.new_app_options'),
)

export const fetchAppPreflight = readFn
  // Both fields are checked for their type and nothing more. This runs on
  // every keystroke in the create form, against a name the operator has not
  // finished choosing and a repository GitHub may well have called `My.Repo`
  // — the form's own `appNameError` is what says so, and refusing here would
  // turn a red input box into a failed request behind it.
  .validator(
    asValidator(
      withMessage(
        obj({
          name: withMessage(str, 'expected a name'),
          // Absent, undefined and null are all "no image".
          image: withMessage(optional(nullable(str), null), 'expected an image or null'),
        }),
        'expected a name and an image',
      ),
    ),
  )
  .handler(async (): Promise<AppPreflight> => controllerOwned('registry.app_preflight'))

export const createAppFn = adminFn
  // The field rules are validateNewApp's (lib/apps/validate.ts) — including
  // the name, which it checks with appNameError so a create refuses a reserved
  // or taken label too. All this owes is a record to hand it.
  .validator(asValidator(withMessage(obj({ app: recordField }), 'expected an app to create')))
  .handler(async (): Promise<CreatedApp> => controllerOwned('registry.create_app'))

export const deleteAppFn = adminFn
  .validator(asValidator(withMessage(obj({ name: appNameField }), 'expected an app name')))
  .handler(async (): Promise<{ ok: true }> => controllerOwned('registry.delete_app'))

/** Retry the step a new app stopped at: its register, its first build, or the Apply that sets it up. */
export const retryAppSetupFn = adminFn
  .validator(asValidator(withMessage(obj({ name: appNameField }), 'expected an app name')))
  .handler(async (): Promise<Result<null>> => controllerOwned('registry.retry_app_setup'))

export const saveApp = adminFn
  // The field values are checked in validateAppPatch, where the field list
  // lives; this is the shape around them.
  .validator(
    asValidator(
      withMessage(
        obj({
          patch: withMessage(recordField, 'patch must be an object'),
          name: appNameField,
        }),
        'expected an app edit',
      ),
    ),
  )
  .handler(async (): Promise<{ ok: true }> => controllerOwned('registry.save_app'))

/**
 * Publish an apply request — an adapter over host/apply-flow.ts, which owns
 * the whole check-and-write. The commit is recorded under `context.actor`
 * (server/fn.ts).
 */
export const applyRegistry = adminFn.handler(
  // The outcome's `code` stops here: it exists for the MCP `apply` tool, whose
  // machine caller branches on it, and the button has nothing to do with it
  // but read the sentence.
  async ({
    context,
  }): Promise<Result<{ id: string; changed: { name: string; fields: string[] }[] }>> => {
    const { runApply } = await import('../host/apply-flow')
    const outcome = await runApply(await context.ctx(), context.actor)
    return outcome.ok
      ? { ok: true, value: { id: outcome.id, changed: outcome.changed } }
      : { ok: false, reason: outcome.reason }
  },
)

/** The Apply bar's Discard: everything pending back to the last Apply (host/apply-flow.ts). */
export const discardPending = adminFn.handler(
  async ({ context }): Promise<Result<{ discarded: string[]; kept: string[] }>> => {
    const { discardChanges } = await import('../host/apply-flow')
    return discardChanges(await context.ctx(), context.actor)
  },
)

export const fetchApplyStatus = readFn.handler(async ({ context }) => {
  const { readApplyStatus } = await import('../host/apply')
  return readApplyStatus(await context.ctx())
})

/** Everything the next Apply would do, for the bar every page draws (host/pending-apply.ts). */
export const fetchPendingApply = readFn.handler(async ({ context }) => {
  const { pendingApply } = await import('../host/pending-apply')
  return pendingApply(await context.ctx())
})

export const triggerDeploy = adminFn
  // The one server function here whose request is the bare name rather than a
  // record around it.
  .validator(asValidator(appNameField))
  .handler(async (): Promise<RootAnswer> => controllerOwned('deploy.trigger'))

export const revealEnvVar = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({
          key: withMessage(nonEmptyStringField, 'expected a variable name'),
          name: appNameField,
        }),
        'expected an app and a variable',
      ),
    ),
  )
  .handler(async (): Promise<{ value: string }> => controllerOwned('apps.variable_reveal'))

// ── the app-secrets editor ────────────────────────────────────────────────
//
// Write-only, and the validator is where that starts. The VALUE is never
// echoed back by any of these: each answers with the host's words, which name
// keys and a commit, and there is no function anywhere that reads a secret out
// of the sops file — the container could not answer one.

export const setAppSecretFn = adminFn
  // The key's shape is checked here AND in lib/apps/secrets.ts AND by the
  // host agent. This one is the parse that lets the rest of the function
  // treat it as a name; the refusal an operator reads comes from the next.
  .validator(
    asValidator(
      withMessage(
        obj({
          key: secretKeyField,
          value: withMessage(str, 'expected a value'),
          name: appNameField,
        }),
        'expected an app, a variable and a value',
      ),
    ),
  )
  .handler(async (): Promise<RootAnswer> => controllerOwned('registry.set_app_secret'))

export const removeAppSecretFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({ key: secretKeyField, name: appNameField }),
        'expected an app and a variable',
      ),
    ),
  )
  .handler(async (): Promise<RootAnswer> => controllerOwned('registry.remove_app_secret'))

export const cloneWorkspaceFn = adminFn
  // A string, then the allowlist in lib/apps/workspaces.ts — which is the
  // check that matters and cannot live here, since it is built from the
  // registry.
  .validator(asValidator(withMessage(obj({ repo: str }), 'expected a repo')))
  .handler(async (): Promise<RootAnswer> => controllerOwned('registry.clone_workspace'))

/**
 * Run one of an app's scheduled tasks now, rather than at its next elapse.
 *
 * `taskIdField` is lib/tasks's `isTaskId` — the same rule the export and the generated unit
 * name are built from — and it is the boundary that matters most on this page:
 * what this request names becomes part of a systemd unit that ROOT starts. So
 * the charset is refused here, the task is checked against the app's DECLARED
 * list in lib/apps/tasks.ts, and the host agent checks it a third time. None
 * of the three is meant to be the only one.
 */
export const runTaskNow = adminFn
  .validator(
    asValidator(
      withMessage(obj({ name: appNameField, task: taskIdField }), 'expected an app and a task'),
    ),
  )
  .handler(async (): Promise<RootAnswer> => controllerOwned('registry.run_task_now'))

// ── off-box sites (core/offbox/) ────────────────────────────────────────────

const offboxId = withMessage(obj({ id: str }), 'expected a site id')

/** One discovered site, from the cached list; null when no platform lists it. */
export const fetchOffboxSite = readFn
  .validator(asValidator(offboxId))
  .handler(
    async (): Promise<(ExternalApp & { hasIcon: boolean }) | null> =>
      controllerOwned('registry.offbox_site'),
  )

/**
 * The detail page's own read of one site — its platform asked afresh: the
 * publishes, the domains, and for Vercel the analytics and the firewall.
 * Streamed behind the page; null when the platform no longer answers for it.
 */
export const fetchOffboxDetail = readFn
  .validator(asValidator(offboxId))
  .handler(async (): Promise<OffboxDetail | null> => controllerOwned('offbox.get'))
