import { releaseSources } from '../../lib/release-sources'
import feeds from './feeds.json'

export type MonitoringComponent = keyof typeof feeds
export const releases = releaseSources(feeds)
