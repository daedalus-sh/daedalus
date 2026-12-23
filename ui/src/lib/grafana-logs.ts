import type { LogSource } from './log-source'
import type { Site } from './site'

const picks = (s: LogSource): string =>
  'home' in s
    ? 'stack=~".+"'
    : 'units' in s
      ? `unit=~${JSON.stringify(s.units)}`
      : Object.entries(s)
          .map(([k, v]) => `${k}=${JSON.stringify(v)}`)
          .join()

/** The same log in Grafana, for a longer or a free search. */
export function grafanaLogs(site: Site, source: LogSource, find: string, window: string): string {
  const panes = {
    a: {
      datasource: 'loki-default',
      queries: [
        {
          refId: 'A',
          expr: `{${picks(source)}}${find === '' ? '' : ` |= ${JSON.stringify(find)}`}`,
        },
      ],
      range: { from: `now-${window}`, to: 'now' },
    },
  }
  return `${site.grafanaUrl}/explore?schemaVersion=1&orgId=1&panes=${encodeURIComponent(JSON.stringify(panes))}`
}
