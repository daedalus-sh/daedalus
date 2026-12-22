import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { MatrixData } from './matrix'
import type { ProtonData } from './proton'
import type { RelayData } from './relay'

export type Tabs = {
  relay: RelayData
  proton: ProtonData
  matrix: MatrixData
}

export type CommunicationsData = TabPayload<typeof manifest, Tabs>
