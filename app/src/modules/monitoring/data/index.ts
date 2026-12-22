import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { AlertsData } from './alerts'
import type { JobsData } from './jobs'
import type { LogsData } from './logs'
import type { MetricsData } from './metrics'
import type { ProbesData } from './probes'

export type Tabs = {
  alerts: AlertsData
  probes: ProbesData
  metrics: MetricsData
  logs: LogsData
  jobs: JobsData
}

export type MonitoringData = TabPayload<typeof manifest, Tabs>
