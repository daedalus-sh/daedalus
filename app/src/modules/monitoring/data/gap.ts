import { controllerInput } from '../../../core/bridge'
import { EMPTY_GAP, versionGap } from '../../../lib/dashboard/github'
import { imageVersion, type RunningVersion } from '../../../lib/dashboard/images'
import { type MonitoringComponent, releases } from '../releases'

export function monitoringGap(component: MonitoringComponent, running: string | null) {
  const { repo, opts } = releases[component]
  return versionGap(repo, running, opts)
}

// An input the controller fills (agent/src/service/web/daily/inputs.rs) is
// left at what a failed read gives here: no version, an empty gap.
const UNREAD: RunningVersion = { version: null, source: 'unknown', revision: null }

/** `imageVersion(container)`, unless the controller owns input `id`. */
export function ownedImage(id: string, container: string): Promise<RunningVersion> {
  return controllerInput(id) ? Promise.resolve(UNREAD) : imageVersion(container)
}

/** `monitoringGap`, unless the controller owns input `id`. */
export function ownedGap(id: string, component: MonitoringComponent, running: string | null) {
  return controllerInput(id) ? Promise.resolve(EMPTY_GAP) : monitoringGap(component, running)
}
