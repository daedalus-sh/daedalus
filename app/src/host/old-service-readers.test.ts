// Phase 6.1 moved the service tabs' reads to the controller's readers (the
// modules, services, host, metrics, Cloudflare and feed readers, each with
// its own key), and 6.1.6 removed the app's own: each tab leaves the fields
// at an unanswered read's value for the controller to fill, and the keys left
// the app's container. This keeps them removed.
//
// The app still holds three credentials, each for a consumer another area
// moves: Cloudflare's token and Vercel's (Settings, 6.5) and Pocket ID's
// admin key (the profile's reads and writes, 6.4). A new `ctx.secret` name
// fails here: read the service in a controller reader instead, with its own
// key, and fill the field through the bridge.

import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const SRC = 'src'

/** The `ctx.secret` names the app may still read. */
const KEPT_SECRETS = ['CF_API_TOKEN', 'POCKETID_KEY', 'VERCEL_API_TOKEN']

/** The service keys 6.1.6 withdrew from the container. */
const WITHDRAWN = [
  'JELLYFIN_API_KEY',
  'SONARR_API_KEY',
  'RADARR_API_KEY',
  'BAZARR_API_KEY',
  'PROWLARR_API_KEY',
  'SEERR_API_KEY',
  'QBT_USER',
  'QBT_PASS',
  'IMMICH_API_KEY',
  'NEXTCLOUD_KEY',
  'HASS_API_KEY',
  'GROCY_API_KEY',
  'N8N_API_KEY',
  'OPENWEBUI_KEY',
  'CALIBREWEB_USER',
  'CALIBREWEB_PASS',
  'GRAFANA_USER',
  'GRAFANA_PASS',
  'HEALTHCHECKS_API_KEY',
]

/** The endpoints only a removed reader dialled. */
const WITHDRAWN_ENV = ['PIHOLE_URL', 'ROUTER_URL', 'INTERCEPT_API']

/** The removed readers, by name: none may be defined again. */
const REMOVED = [
  'answeredSplit',
  'assembleMinutes',
  'assembleRuns',
  'buildRoutes',
  'callerName',
  'callersOf',
  'cfReadError',
  'cfTunnel',
  'clientHost',
  'controlOrigin',
  'failedOf',
  'fetchResolver',
  'fetchZone',
  'forwardAuthClient',
  'idpAuditLog',
  'idpClients',
  'idpGroups',
  'idpSettings',
  'idpUsers',
  'keyPolicy',
  'listExecutions',
  'litellmVersion',
  'loadAsked',
  'loadCfTunnel',
  'loadRouter',
  'loadTraefik',
  'piholeSid',
  'queryTypes',
  'ranOn',
  'readT3RestartConfirm',
  'requestsOf',
  'routedBy',
  'servedHosts',
  'summariseTunnel',
  'upstreamRows',
  'volumeOf',
]

const GONE = ['src/core/identity/pocket-id.ts']

/** The server functions the controller answers alone: their handlers throw. */
const CONTROLLER_ONLY = {
  'src/server/communications.ts': ['readBridge', 'readMatrix'],
  'src/server/t3code.ts': ['restartConfirm', 'readT3Code'],
}

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return files(path)
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : []
  })
}

/** The code without its comments: a comment may name a reader or a key. */
const code = (text: string) =>
  text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/.*$/gm, '$1')

/** The engine's module pages, beside the app's own sources. */
const PAGES = '../nix/modules'

const sources = [
  ...files(SRC),
  ...(existsSync(PAGES) ? files(PAGES).filter((f) => f.includes('/page/')) : []),
].map((f) => ({ f, text: code(readFileSync(f, 'utf8')) }))

describe('the service readers 6.1.6 removed', () => {
  it('leave the app three credentials', () => {
    const names = new Set(
      sources.flatMap(({ text }) =>
        [...text.matchAll(/\bsecret\(\s*'([A-Z0-9_]+)'/g)].map((m) => m[1] ?? ''),
      ),
    )
    expect([...names].sort()).toEqual(KEPT_SECRETS)
  })

  it('name no withdrawn key or endpoint', () => {
    const naming = sources.flatMap(({ f, text }) =>
      [...WITHDRAWN, ...WITHDRAWN.map((k) => `DASH_${k}`), ...WITHDRAWN_ENV]
        .filter((name) => new RegExp(`['"\`]${name}['"\`]|\\b${name}:`).test(text))
        .map((name) => `${f}: ${name}`),
    )
    expect(naming).toEqual([])
  })

  it('are not defined again', () => {
    const defining = sources.flatMap(({ f, text }) =>
      REMOVED.filter((name) =>
        new RegExp(`\\b(?:function\\s+${name}\\b|(?:const|let)\\s+${name}\\s*=)`).test(text),
      ).map((name) => `${f}: ${name}`),
    )
    expect(defining).toEqual([])
    expect(GONE.filter((f) => existsSync(f))).toEqual([])
  })

  it('leave the controller the server functions it answers', () => {
    for (const [f, readers] of Object.entries(CONTROLLER_ONLY)) {
      const text = code(readFileSync(f, 'utf8'))
      expect(
        readers.filter((r) => text.includes(r)),
        f,
      ).toEqual([])
      expect(text).toMatch(/read by the controller only/)
    }
  })
})
