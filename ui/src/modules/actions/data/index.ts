import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { MinutesData } from './minutes'
import type { RunnersData } from './runners'
import type { RunsData } from './runs'
import type { WorkflowsData } from './workflows'

export type Tabs = {
  runs: RunsData
  workflows: WorkflowsData
  minutes: MinutesData
  runners: RunnersData
}

export type ActionsData = TabPayload<typeof manifest, Tabs>
