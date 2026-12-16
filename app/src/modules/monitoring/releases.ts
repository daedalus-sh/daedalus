import type { ReleaseSource } from '../../lib/dashboard/image-repos'
import { TWO_OR_THREE } from '../../lib/release-tags'
import feeds from './feeds.json'

export type MonitoringComponent = keyof typeof feeds

// Updates, the tab loaders and the Rust edge reader share this inventory.
export const releases = Object.fromEntries(
  Object.entries(feeds).map(([id, source]) => {
    const opts = {
      ...('sameMajor' in source && { sameMajor: source.sameMajor }),
      ...('optionalPatch' in source && source.optionalPatch && { tag: TWO_OR_THREE }),
    }
    return [id, Object.keys(opts).length ? { repo: source.repo, opts } : { repo: source.repo }]
  }),
) as Record<MonitoringComponent, ReleaseSource>
