import { describe, expect, it } from 'vitest'
import { called } from './called'

describe('called', () => {
  it('says a name in words', () => {
    for (const [unit, name] of [
      ['podman-pg.service', 'PostgreSQL'],
      ['open-webui', 'Open WebUI'],
      ['app-iris', 'iris'],
      ['app-iris-deploy.service', 'New versions of iris'],
      ['app-db-open_webui-bootstrap', 'Database of Open WebUI'],
      ['app-db-exporter', 'Figures of the databases'],
      ['mcp-seerr', 'Seerr for Claude'],
      ['jellyfin-logs', 'Lines of Jellyfin'],
      ['daedalus-apply@404da1.service', 'Apply'],
      ['nextcloud-ffmpeg', 'Nextcloud, video'],
      ['angry_jennings', 'Started by hand (angry_jennings)'],
      ['claude-session-01d9721c-c869-5c40-88c0-1', 'Claude session 01d9721c'],
    ] as const)
      expect(called(unit)).toBe(name)
  })
})
