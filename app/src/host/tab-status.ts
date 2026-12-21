import { captureStatus } from '../core/status-inputs'
import type { ModuleManifest } from '../lib/modules/manifest'

// Whether each tab's subject is answering — the dots on a module page's tab
// row (server/tab-status.ts) and, rolled up per module, the rail's dots
// (the controller's `shell.rail_badges`). The controller reads them (`shell.status.metrics`):
// this hands it the manifests, and it fills the answer in.

/** Tab id → is its subject answering. `null` = nothing probes it. */
export type TabStatus = Record<string, boolean | null>

/** Every given module's tab statuses, by module id, filled by the controller. */
export function tabStatuses(
  specs: readonly Pick<ModuleManifest, 'id' | 'tabs'>[],
): Record<string, TabStatus> {
  if (!captureStatus(specs)) throw new Error('tab status is read by the controller only')
  return {}
}
