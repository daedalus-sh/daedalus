// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  ActionPreview,
  ModuleManifest,
  ModulePage,
  ModulePayload,
  ModuleSwitch,
  ModuleTabs,
  RootAnswer,
} from '../lib/operation-types'

export const forgetIntegrationFn = operation<
  { id: string },
  { ok: true }
>('integrations.forget', 'W')

export const fetchScreenFn = operation<
  { node: string; integration: string; since: string | null },
  { at: string; width: number; height: number; src: string } | null
>('integrations.screen', 'R')

export const previewModuleAction = operation<
  { module: string; action: string },
  ActionPreview | null
>('modules.action_preview', 'R')

export const runModuleAction = operation<
  { module: string; action: string; binding: string },
  RootAnswer
>('modules.action_run', 'W')

export const fetchActiveModules = operation<
  undefined,
  ModuleManifest[]
>('modules.active_modules', 'R')

export const fetchModuleSwitchFn = operation<
  { ids: string[] },
  ModuleSwitch[]
>('modules.module_switch', 'R')

export const fetchModuleSwitches = operation<
  undefined,
  ModuleSwitch[]
>('modules.module_switches', 'R')

export const fetchModulePage = operation<
  { category: string; page: string },
  ModulePage | null
>('modules.page', 'R')

export const fetchProbeHealth = operation<
  { probes: string[] },
  Record<string, boolean | null>
>('modules.probe_health', 'R')

export const setModuleEnabledFn = operation<
  { id: string; enabled: boolean },
  { ok: true } | { ok: false; reason: string }
>('modules.set_module_enabled', 'W')

export const setModuleWebFn = operation<
  { id: string; name: string; label?: string | null; public?: boolean | null },
  { ok: true } | { ok: false; reason: string }
>('modules.set_module_web', 'W')

export const fetchModuleTabs = operation<
  undefined,
  ModuleTabs
>('modules.tabs', 'R')

export const fetchModuleBoards = operation<
  { module: string; tab: string },
  ModulePayload
>('tab.read', 'R')
