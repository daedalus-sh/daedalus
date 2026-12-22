import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { BackupsData } from './backups'
import type { BoardData } from './board'
import type { BuildData } from './build'
import type { ClaudeData, ShotterTab } from './claude'
import type { DisksData } from './disks'
import type { HostData } from './host'
import type { MemoryData } from './memory'
import type { PoolsData } from './pools'
import type { T3CodeData } from './t3code'
import type { UpdatesData } from './updates'

export type Tabs = {
  host: HostData
  memory: MemoryData
  disks: DisksData
  pools: PoolsData
  build: BuildData
  board: BoardData
  updates: UpdatesData
  backups: BackupsData
  claude: ClaudeData
  shotter: ShotterTab
  t3code: T3CodeData
}

export type SystemData = TabPayload<typeof manifest, Tabs>
