import type { GapOptions, ReleaseKind } from './dashboard/github'
import type { ReleaseSource } from './dashboard/image-repos'
import { ARR_TAG, CALENDAR_TAG, TWO_OR_THREE } from './release-tags'

type Feed = {
  repo: string
  format?: string
  sameMajor?: boolean
  notesWhenUnknown?: boolean
  branch?: string
  kind?: string
}

function kindOf(kind: string | undefined): ReleaseKind | undefined {
  if (kind === undefined || kind === 'python' || kind === 'tags' || kind === 'postgres') return kind
  throw new Error('Unknown release kind')
}

function options(format: string | undefined): GapOptions {
  switch (format) {
    case undefined:
      return {}
    case 'short':
      return { tag: TWO_OR_THREE }
    case 'build':
      return { tag: ARR_TAG }
    case 'n8n':
      return { tag: /^n8n@(\d+\.\d+\.\d+)$/ }
    case 'hevy':
      return { tag: /^hevy-mcp@(\d+\.\d+\.\d+)$/ }
    case 'torrent':
      return { tag: /^release-(\d+\.\d+\.\d+)$/ }
    case 'date':
      return { tag: /^(\d{4}\.\d{2}\.\d{2})$/ }
    case 'hermes':
      return { tag: CALENDAR_TAG, byName: /^Hermes Agent v(\d+\.\d+\.\d+)/ }
    default:
      throw new Error('Unknown release format')
  }
}

// Only the existing reader's options cross this boundary. Request limits
// for the Rust transport are independent of version parsing.
export function releaseSources<T extends Record<string, Feed>>(
  feeds: T,
): Record<keyof T, ReleaseSource> {
  return Object.fromEntries(
    Object.entries(feeds).map(([id, feed]) => {
      const opts = options(feed.format)
      if (feed.sameMajor) opts.sameMajor = true
      if (feed.notesWhenUnknown) opts.notesWhenUnknown = true
      const kind = kindOf(feed.kind)
      if (kind === 'python' || kind === 'tags') opts.kind = kind
      const source: ReleaseSource = { repo: feed.repo }
      if (feed.branch) source.branch = feed.branch
      if (kind !== undefined) source.kind = kind
      if (Object.keys(opts).length) source.opts = opts
      return [id, source]
    }),
  ) as Record<keyof T, ReleaseSource>
}
