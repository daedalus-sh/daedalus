// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  AppDetailData,
  AppListData,
  AppPreflight,
  AppTabData,
  ApplyPlan,
  ApplyStatus,
  CreatedApp,
  ExternalApp,
  ImagesData,
  NewAppOptions,
  OffboxDetail,
  PackagesData,
  PendingApply,
  Result,
  RootAnswer,
} from '../lib/operation-types'

export const applyRegistry = operation<
  { digest: string | null },
  { ok: true; value: { id: string; changed: ApplyPlan['changed'] } } | { ok: false; reason: string; pending?: ApplyPlan }
>('apply', 'W')

export const discardPending = operation<
  undefined,
  Result<{ discarded: string[]; kept: string[] }>
>('apply.discard', 'W')

export const fetchPendingApply = operation<
  undefined,
  PendingApply
>('apply.preview', 'R')

export const fetchApplyStatus = operation<
  undefined,
  ApplyStatus
>('apply.status', 'R')

export const fetchApp = operation<
  { name: string },
  AppDetailData | null
>('apps.get', 'R')

export const fetchApps = operation<
  undefined,
  AppListData
>('apps.list', 'R')

export const revealEnvVar = operation<
  { key: string; name: string },
  { value: string }
>('apps.variable_reveal', 'R')

export const triggerDeploy = operation<
  string,
  RootAnswer
>('deploy.trigger', 'W')

export const fetchOffboxDetail = operation<
  { id: string },
  OffboxDetail | null
>('offbox.get', 'R')

export const fetchAppPreflight = operation<
  { name: string; image?: string | null },
  AppPreflight
>('registry.app_preflight', 'R')

export const fetchAppTab = operation<
  { tab: string; accessWindow: '7d' | '30d' | '24h'; name: string },
  AppTabData
>('registry.app_tab', 'R')

export const cloneWorkspaceFn = operation<
  { repo: string },
  RootAnswer
>('registry.clone_workspace', 'W')

export const createAppFn = operation<
  { app: Record<string, unknown> },
  CreatedApp
>('registry.create_app', 'W')

export const deleteAppFn = operation<
  { name: string },
  { ok: true }
>('registry.delete_app', 'W')

export const fetchImagesTab = operation<
  undefined,
  ImagesData
>('registry.images_tab', 'R')

export const fetchNewAppOptions = operation<
  undefined,
  NewAppOptions
>('registry.new_app_options', 'R')

export const fetchOffboxSite = operation<
  { id: string },
  (ExternalApp & { hasIcon: boolean }) | null
>('registry.offbox_site', 'R')

export const fetchPackagesTab = operation<
  undefined,
  PackagesData
>('registry.packages_tab', 'R')

export const removeAppSecretFn = operation<
  { key: string; name: string },
  RootAnswer
>('registry.remove_app_secret', 'W')

export const retryAppSetupFn = operation<
  { name: string },
  Result<null>
>('registry.retry_app_setup', 'W')

export const runTaskNow = operation<
  { name: string; task: string },
  RootAnswer
>('registry.run_task_now', 'W')

export const saveApp = operation<
  { patch: Record<string, unknown>; name: string },
  { ok: true }
>('registry.save_app', 'W')

export const setAppSecretFn = operation<
  { key: string; value: string; name: string },
  RootAnswer
>('registry.set_app_secret', 'W')
