import type { VersionGap } from '../../../lib/dashboard/github'
import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { IdpData } from './signin'

export type Tabs = {
  house: object
  photos: object
  files: object
  signin: IdpData
  tools: ToolsData
}

export type HomeData = TabPayload<typeof manifest, Tabs>

type ToolsData = {
  version: string | null
  gap: VersionGap
  /** What its own health endpoint says, in its own word. */
  status: string | null
}
