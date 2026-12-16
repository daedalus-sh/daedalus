import { versionGap } from '../../../lib/dashboard/github'
import { type MonitoringComponent, releases } from '../releases'

export function monitoringGap(component: MonitoringComponent, running: string | null) {
  const { repo, opts } = releases[component]
  return versionGap(repo, running, opts)
}
