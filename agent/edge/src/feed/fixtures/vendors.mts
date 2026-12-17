// What Node's real collectors answer for the outside feeds that are not
// GitHub release lists: PostgreSQL's release pages, the Chromium browsers'
// vendor feeds, Paper and Mojang for Minecraft, Wube for Factorio, and the
// registry's RDAP. Recorded for the Rust parity test (agent/edge/src/feed/
// live/vendors.rs `parity`). Run by vendors.sh, one case per process so that
// no case sees another's cache; never by hand.
//
// The code under test is the app's own: postgresGap, browserLatest,
// loadMinecraftUpdate, rdap, and the unexported readers of the two game tabs
// (minecraft.ts latestRelease and paperBuilds, factorio.ts fetchFeed, chain
// and fetchChangelog), which vendors.sh exports from the copy and nothing
// else. The Factorio projection below is loadFactorio's own glue, line for
// line, without its Loki, Prometheus and site reads. Only the outside is
// replaced: `fetch` answers from the replies recorded in fixtures/vendors
// (real replies of 2026-12-17, trimmed to what the readers use; an
// unrecorded URL is a network failure), and the clock is fixed.
import { readFileSync } from 'node:fs'

const NOW = '2026-12-17T15:00:00.000Z'
const FIXTURES = '/w/agent/edge/src/feed/fixtures/vendors'

type Reply = { status: number; file?: string; body?: string; headers?: Record<string, string> }
type Case = {
  name: string
  feed: 'postgres' | 'browsers' | 'minecraft' | 'factorio' | 'registration' | 'installer' | 'board'
  args: unknown
  upstream: Record<string, Reply>
  /** Node's value differs from Rust's on purpose; the parity test names how. */
  divergence?: string
}

const file = (name: string): Reply => ({ status: 200, file: name })
const down: Reply = { status: 503, body: '' }
const moved: Reply = { status: 302, body: '', headers: { location: 'https://www.postgresql.org/docs/release/18.6/' } }

// ── PostgreSQL ────────────────────────────────────────────────────────────

const PG = 'https://www.postgresql.org'
const pgPages = {
  [`${PG}/versions.json`]: file('pg-versions.json'),
  [`${PG}/docs/release/18.7/`]: file('pg-18.7.html'),
  [`${PG}/docs/release/18.6/`]: file('pg-18.6.html'),
  [`${PG}/docs/release/18.5/`]: moved,
  [`${PG}/docs/release/18.4/`]: file('pg-18.4.html'),
  [`${PG}/docs/release/17.12/`]: file('pg-17.12.html'),
}
const postgres = (name: string, reported: string | null, upstream = pgPages, divergence?: string): Case => ({
  name: `postgres, ${name}`,
  feed: 'postgres',
  args: { reported },
  upstream,
  divergence,
})

// ── browsers ──────────────────────────────────────────────────────────────

const CHROME = (p: string) =>
  `https://versionhistory.googleapis.com/v1/chrome/platforms/${p}/channels/stable/versions?pageSize=1`
const EDGE = 'https://edgeupdates.microsoft.com/api/products?view=enterprise'
const BRAVE = 'https://api.github.com/repos/brave/brave-browser/releases/latest'
const browserFeeds = {
  [CHROME('win64')]: file('chrome-win64.json'),
  [CHROME('mac_arm64')]: file('chrome-mac_arm64.json'),
  [CHROME('mac')]: file('chrome-mac.json'),
  [CHROME('linux')]: file('chrome-linux.json'),
  [EDGE]: file('edge.json'),
  [BRAVE]: file('brave.json'),
}
const browsers = (name: string, kinds: string[], os: string, arch: string, upstream = browserFeeds, divergence?: string): Case => ({
  name: `browsers, ${name}`,
  feed: 'browsers',
  args: { kinds, os, arch },
  upstream,
  divergence,
})

// ── Minecraft ─────────────────────────────────────────────────────────────

const PAPER = 'https://fill.papermc.io/v3/projects/paper'
const MANIFEST = 'https://launchermeta.mojang.com/mc/game/version_manifest_v2.json'
const NOTES = 'https://launchercontent.mojang.com/v2'
const mcFeeds = {
  [MANIFEST]: file('mc-manifest.json'),
  [PAPER]: file('paper.json'),
  [`${PAPER}/versions/26.3/builds`]: file('paper-26.3.json'),
  [`${PAPER}/versions/26.4/builds`]: file('paper-26.4.json'),
  [`${NOTES}/javaPatchNotes.json`]: file('mojang-notes.json'),
  [`${NOTES}/javaPatchNotes/26-4.json`]: file('mojang-26-4.json'),
}
const minecraft = (name: string, version: string, build: string, upstream = mcFeeds, divergence?: string): Case => ({
  name: `minecraft, ${name}`,
  feed: 'minecraft',
  args: { version, build },
  upstream,
  divergence,
})

// ── Factorio ──────────────────────────────────────────────────────────────

const WIKI = (series: string) =>
  'https://wiki.factorio.com/api.php?action=parse&format=json&formatversion=2' +
  `&prop=wikitext&page=${encodeURIComponent(`Version_history/${series}`)}`
const faFeeds = {
  'https://factorio.com/api/latest-releases': file('fa-latest.json'),
  'https://updater.factorio.com/get-available-versions': file('fa-graph.json'),
  'https://factorio.com/blog/rss': file('fa-rss.xml'),
  [WIKI('2.1.0')]: file('fa-wiki-2.1.json'),
}
const factorio = (name: string, installed: string, upstream = faFeeds, divergence?: string): Case => ({
  name: `factorio, ${name}`,
  feed: 'factorio',
  args: { installed },
  upstream,
  divergence,
})

// ── RDAP ──────────────────────────────────────────────────────────────────

const RDAP = 'https://rdap.identitydigital.services/rdap/domain/about.me'

// ── installers ────────────────────────────────────────────────────────────

const GH = (repo: string) => `https://api.github.com/repos/${repo}/releases?per_page=60`
const RUNNER = { [GH('actions/runner')]: file('gh-runner.json') }
const LEMONADE = { [GH('lemonade-sdk/lemonade')]: file('gh-lemonade.json') }
const runner = (os: string, arch: string, upstream: Record<string, Reply> = RUNNER): Case => ({
  name: `runner, ${os} ${arch}${upstream === RUNNER ? '' : ', GitHub down'}`,
  feed: 'installer',
  args: { provider: 'runner', os, arch },
  upstream,
})
const lemonade = (
  name: string,
  target: { os: string; arch: string; os_name?: string; os_version?: string },
  version?: string,
  upstream: Record<string, Reply> = LEMONADE,
): Case => ({
  name: `lemonade, ${name}`,
  feed: 'installer',
  args: { provider: 'lemonade', os_name: '', os_version: '', ...target, version: version ?? null },
  upstream,
})

// ── the board (MSI) ───────────────────────────────────────────────────────

// One MSI board's real releases (MS-7D98, recorded 2026-12-17): each key's
// HEAD on download-2, and a 16 KiB Range read of each release that exists.
// download.msi.com answers every request with a redirect to download-2.
const MSI_HEADS: Record<string, { status: number; lm: string; cl: string; range?: string }> = JSON.parse(
  readFileSync(`${FIXTURES}/msi/heads.json`, 'utf8'),
)
const MSI = (host: string, key: string) => `https://${host}/bos_exe/mb/7D98v${key}.zip`
const msi = (overrides: Record<string, Reply> = {}): Record<string, Reply> => {
  const out: Record<string, Reply> = {}
  for (const minor of '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ') {
    for (const major of '123') {
      const key = `${major}${minor}`
      out[MSI('download.msi.com', key)] = { status: 302, body: '', headers: { location: MSI('download-2.msi.com', key) } }
      const head = MSI_HEADS[key]
      out[`HEAD ${MSI('download-2.msi.com', key)}`] =
        head === undefined || head.status === 404
          ? { status: 404, body: '' }
          : { status: 200, body: '', headers: { 'last-modified': head.lm, 'content-length': head.cl } }
      if (head?.range !== undefined) {
        out[`GET ${MSI('download-2.msi.com', key)}`] = {
          status: 206,
          file: `msi/7D98v${key}.bin`,
          headers: { 'content-range': head.range },
        }
      }
    }
  }
  return { ...out, ...overrides }
}
const board = (name: string, args: { vendor: string | null; product: string | null; bios_version: string | null }, upstream = msi()): Case => ({
  name: `board, ${name}`,
  feed: 'board',
  args,
  upstream,
})
const MSI_BOARD = { vendor: 'Micro-Star International Co., Ltd.', product: 'MAG Z790 TOMAHAWK WIFI (MS-7D98)' }

const CASES: Case[] = [
  board('two behind', { ...MSI_BOARD, bios_version: '1.H0' }),
  board('current', { ...MSI_BOARD, bios_version: '1.J0' }),
  board('a version MSI never names', { ...MSI_BOARD, bios_version: 'F7' }),
  board('a probe refused', { ...MSI_BOARD, bios_version: '1.H0' }, msi({ [`HEAD ${MSI('download-2.msi.com', '1C')}`]: { status: 503, body: '' } })),
  board('one note refused', { ...MSI_BOARD, bios_version: '1.H0' }, msi({ [`GET ${MSI('download-2.msi.com', '15')}`]: { status: 503, body: '' } })),
  board('MSI down', { ...MSI_BOARD, bios_version: '1.H0' }, {}),
  board('no board code', { vendor: MSI_BOARD.vendor, product: 'PRO B760M-A', bios_version: '1.H0' }, {}),
  board('Apple', { vendor: 'Apple Inc.', product: 'Mac14,3', bios_version: null }, {}),
  board('another vendor', { vendor: 'ASUSTeK COMPUTER INC.', product: 'PRIME B650-PLUS', bios_version: '3024' }, {}),
  board('no vendor', { vendor: null, product: null, bios_version: null }, {}),

  runner('linux', 'x86_64'),
  runner('linux', 'aarch64'),
  runner('macos', 'arm64'),
  runner('windows', 'x86_64'),
  runner('freebsd', 'x86_64'),
  runner('linux', 'x86_64', { [GH('actions/runner')]: down }),
  lemonade('windows newest', { os: 'windows', arch: 'x86_64' }),
  lemonade('mac', { os: 'macos', arch: 'arm64' }),
  lemonade('fedora 43', { os: 'linux', arch: 'x86_64', os_name: 'Fedora Linux', os_version: '43' }),
  lemonade('fedora 41, no package', { os: 'linux', arch: 'x86_64', os_name: 'Fedora Linux', os_version: '41' }),
  lemonade('ubuntu arm', { os: 'linux', arch: 'aarch64', os_name: 'Ubuntu', os_version: '24.04' }),
  lemonade('arch linux', { os: 'linux', arch: 'x86_64', os_name: 'Arch Linux', os_version: '' }),
  lemonade('unnamed distribution', { os: 'linux', arch: 'x86_64' }),
  lemonade('an older release', { os: 'windows', arch: 'x86_64' }, 'v2026.50.5'),
  lemonade('a release without v', { os: 'macos', arch: 'arm64' }, '2026.49.0'),
  lemonade('a candidate is no release', { os: 'windows', arch: 'x86_64' }, '2026.52.0'),
  lemonade('GitHub down', { os: 'windows', arch: 'x86_64' }, undefined, { [GH('lemonade-sdk/lemonade')]: down }),

  postgres('three minors behind, one never released', '18.4.0', pgPages,
    'Rust drops 18.5 from behind: the 18.6 notes say it was never released; Node counts it and lists it as a pending release'),
  postgres('current', '18.7.0'),
  postgres('two segments, other major', '17.12'),
  postgres('a major the index no longer lists', '19.0'),
  postgres('index down', '18.4.0', { ...pgPages, [`${PG}/versions.json`]: down }),
  postgres('notes down', '18.7', { [`${PG}/versions.json`]: file('pg-versions.json') }),
  postgres('nothing reported', null),

  browsers('windows x64, every kind', ['chrome', 'edge', 'brave', 'arc', 'chrome'], 'windows', 'x86_64'),
  browsers('mac arm', ['edge', 'chrome'], 'macos', 'arm64'),
  browsers('mac intel', ['chrome', 'brave'], 'macos', 'x86_64'),
  browsers('linux', ['chrome', 'edge'], 'linux', 'x86_64', browserFeeds,
    'Node reads Windows feeds for a Linux node (chromePlatform and edge fall through to win64 and Windows); Rust reads the linux channel and the Linux Edge build'),
  browsers('every feed down', ['chrome', 'edge', 'brave'], 'windows', 'x86_64', {}),

  minecraft('pinned on the newest build of an older game', '26.3', '277'),
  minecraft('behind on builds and a game', '26.3', '266'),
  minecraft('on the newest game', '26.4', '30'),
  minecraft('patch notes down', '26.3', '266', { ...mcFeeds, [`${NOTES}/javaPatchNotes.json`]: down }),
  minecraft('Paper down', '26.3', '266', { [MANIFEST]: file('mc-manifest.json') }),

  factorio('behind stable', '2.1.20'),
  factorio('on stable', '2.1.25'),
  factorio('wiki and feed down', '2.1.20', {
    'https://factorio.com/api/latest-releases': file('fa-latest.json'),
    'https://updater.factorio.com/get-available-versions': file('fa-graph.json'),
  }),
  factorio('no graph', '2.1.20', { ...faFeeds, 'https://updater.factorio.com/get-available-versions': down }),

  { name: 'registration, about.me', feed: 'registration', args: { domain: 'about.me' }, upstream: { [RDAP]: file('rdap.json') } },
  { name: 'registration, down', feed: 'registration', args: { domain: 'about.me' }, upstream: { [RDAP]: down },
    divergence: null },
]

// ── one case ──────────────────────────────────────────────────────────────

const arg = process.argv[2]
if (arg === '--list') {
  process.stdout.write(`${CASES.map((_, i) => i).join('\n')}\n`)
  process.exit(0)
}
const c = CASES[Number(arg)]
if (c === undefined) throw new Error(`no case ${arg}`)

const fixed = Date.parse(NOW)
const RealDate = Date
globalThis.Date = class extends RealDate {
  constructor(...args: unknown[]) {
    super(...((args.length === 0 ? [fixed] : args) as [number]))
  }
  static now() {
    return fixed
  }
} as DateConstructor

const asked: string[] = []
globalThis.fetch = (async (input: string | URL, init?: RequestInit) => {
  const url = String(input)
  asked.push(`${init?.method ?? 'GET'} ${url}`)
  const method = init?.method ?? 'GET'
  const reply = c.upstream[`${method} ${url}`] ?? c.upstream[url]
  if (reply === undefined) throw new TypeError('fetch failed')
  // fetch follows a redirect by itself, keeping a HEAD a HEAD.
  const location = reply.headers?.location
  if ([301, 302, 303, 307, 308].includes(reply.status) && location !== undefined && init?.redirect !== 'manual') {
    return globalThis.fetch(location, init)
  }
  const body = reply.file !== undefined ? readFileSync(`${FIXTURES}/${reply.file}`) : reply.body
  return new Response(body === '' || body === undefined ? null : body, {
    status: reply.status,
    headers: reply.headers,
  })
}) as typeof fetch

const args = c.args as Record<string, never>
let value: unknown
switch (c.feed) {
  case 'postgres': {
    const { postgresGap } = await import('/tmp/app/src/lib/dashboard/postgres.ts')
    value = await postgresGap(args.reported)
    break
  }
  case 'browsers': {
    const { browserLatest } = await import('/tmp/app/src/lib/dashboard/browser-releases.ts')
    value = await browserLatest(args.kinds, args.os, args.arch)
    break
  }
  case 'minecraft': {
    const mc = await import('/tmp/app/src/modules/gaming/data/minecraft.ts')
    const { loadMinecraftUpdate } = await import('/tmp/app/src/modules/gaming/data/minecraft-update.ts')
    const pinned = { version: args.version, build: args.build }
    // loadMinecraft's order: the manifest and the builds, then the update.
    const [latestVersion, builds] = await Promise.all([
      mc.latestRelease(),
      mc.paperBuilds(pinned.version, pinned.build),
    ])
    const update = await loadMinecraftUpdate({} as never, pinned, latestVersion)
    value = { minecraft: { latestVersion }, builds, update }
    break
  }
  case 'factorio': {
    const fa = await import('/tmp/app/src/modules/gaming/data/factorio.ts')
    const installed: string = args.installed
    // loadFactorio, the feed half.
    const { getJson } = await import('/tmp/app/src/lib/http.ts')
    const [releases, graph, feed] = await Promise.all([
      getJson<{ stable?: { headless?: string } }>('https://factorio.com/api/latest-releases'),
      getJson<Record<string, { from?: string; to?: string }[]>>(
        'https://updater.factorio.com/get-available-versions',
      ),
      fa.fetchFeed(),
    ])
    const stable = releases?.stable?.headless ?? null
    const behind = fa.chain(graph?.['core-linux_headless64'] ?? [], installed, stable)
    const wanted = behind.length > 0 ? behind : installed === null ? [] : [installed]
    const changelog = await fa.fetchChangelog(wanted)
    value = {
      factorio: { stable, behind },
      options: fa.factorioOptions(installed, stable),
      news: feed,
      changelog,
    }
    break
  }
  case 'installer': {
    if (args.provider === 'runner') {
      const { resolveRunnerRelease } = await import('/tmp/app/src/host/runners/release.ts')
      value = await resolveRunnerRelease(args.os, args.arch)
    } else {
      const { resolveLemonadeRelease } = await import('/tmp/app/src/host/providers/lemonade-release.ts')
      const target = { os: args.os, arch: args.arch, osName: args.os_name, osVersion: args.os_version }
      value = await resolveLemonadeRelease(target, args.version ?? undefined)
    }
    break
  }
  case 'board': {
    const { boardReleases } = await import('/tmp/app/src/lib/dashboard/board-releases.ts')
    value = await boardReleases({ vendor: args.vendor, product: args.product, biosVersion: args.bios_version })
    break
  }
  case 'registration': {
    const { rdap } = await import('/tmp/app/src/modules/network/data/dns-registration.ts')
    value = await rdap(args.domain)
    break
  }
}
process.stdout.write(`${JSON.stringify({ ...c, now: NOW, asked, value })}\n`)
