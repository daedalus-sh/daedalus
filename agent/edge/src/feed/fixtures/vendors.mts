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
import https from 'node:https'
import { EventEmitter } from 'node:events'
import { syncBuiltinESMExports } from 'node:module'
import { Readable } from 'node:stream'

const NOW = '2026-12-17T15:00:00.000Z'
const FIXTURES = '/w/agent/edge/src/feed/fixtures/vendors'

type Reply = { status: number; file?: string; body?: string; headers?: Record<string, string> }
type Case = {
  name: string
  feed: 'postgres' | 'browsers' | 'minecraft' | 'factorio' | 'registration' | 'installer' | 'board' | 'apple' | 'resolve' | 'profiles'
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

// ── 1.1.1.1 ───────────────────────────────────────────────────────────────

const DOH = (name: string) => `https://1.1.1.1/dns-query?name=${encodeURIComponent(name)}&type=A`
const resolve = (name: string, host: string, upstream: Record<string, Reply>): Case => ({
  name: `resolve, ${name}`,
  feed: 'resolve',
  args: { name: host },
  upstream,
})

// ── Minecraft profiles ────────────────────────────────────────────────────

// profileOf (core/site/players.ts) per roster account: Mojang's session
// server and crafthead. Notch's two replies are real (recorded 2026-12-19);
// the rest are built here, each blob the way Mojang encodes one.
const NOTCH = '069a79f4-44e9-4726-a5be-fca90e38aaf5'
const JEB = '853c80ef-3c37-49fd-aa49-938b674adae6'
const SESSION = (uuid: string) => `https://sessionserver.mojang.com/session/minecraft/profile/${uuid.replaceAll('-', '')}`
const FACE = (uuid: string) => `https://crafthead.net/avatar/${uuid.replaceAll('-', '')}/32`
// ASCII, so a body is the same bytes on both sides (only its length and type are read).
const png = (n: number) => 'P'.repeat(n)
const face = (bytes = png(300), type = 'image/png'): Reply => ({ status: 200, body: bytes, headers: { 'content-type': type } })
const blob = (t: unknown, enc: BufferEncoding = 'base64') => Buffer.from(JSON.stringify(t)).toString(enc)
const session = (name: unknown, textures?: unknown): Reply => ({
  status: 200,
  body: JSON.stringify({
    id: 'x',
    name,
    properties: textures === undefined ? [] : [{ name: 'textures', value: textures }],
  }),
})
const notch = {
  [SESSION(NOTCH)]: file('profile-session-notch.json'),
  [FACE(NOTCH)]: { status: 200, file: 'profile-face-notch.png', headers: { 'content-type': 'image/png' } },
}
const profiles = (name: string, uuids: string[], upstream: Record<string, Reply>, divergence?: string): Case => ({
  name: `profiles, ${name}`,
  feed: 'profiles',
  args: { uuids },
  upstream,
  divergence,
})
const jeb = (s: Reply, f: Reply = face()) => ({ [SESSION(JEB)]: s, [FACE(JEB)]: f })

// ── installers ────────────────────────────────────────────────────────────

const GH = (repo: string) => `https://api.github.com/repos/${repo}/releases?per_page=60`
const RUNNER = { [GH('actions/runner')]: file('gh-runner.json') }
// gh-lemonade.json is trimmed to the fields the readers use; each row keeps
// GitHub's own html_url (releases/tag/<tag>), which the notes link to.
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

// Lemonade's notes (lemonadeNotes): the same release list, read by calendar tag.
const notes = (name: string, installed: string | null, upstream: Record<string, Reply> = LEMONADE): Case => ({
  name: `lemonade notes, ${name}`,
  feed: 'lemonade',
  args: { installed },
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

// ── Apple ─────────────────────────────────────────────────────────────────

const APPLE_TABLE = 'https://support.apple.com/en-us/100100'
const APPLE_FEED = 'https://gdmf.apple.com/v2/pmv'
const applePages: Record<string, Reply> = {
  [APPLE_TABLE]: file('apple/table.html'),
  [APPLE_FEED]: file('apple/pmv.json'),
  ["https://developer.apple.com/tutorials/data/documentation/ios-ipados-release-notes/ios-ipados-26_7-release-notes.json"]: { status: 404, body: "" },
  ["https://developer.apple.com/tutorials/data/documentation/ios-ipados-release-notes/ios-ipados-26-release-notes.json"]: file("apple/notes/ios-ipados-26-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/ios-ipados-release-notes/ios-ipados-27_0-release-notes.json"]: { status: 404, body: "" },
  ["https://developer.apple.com/tutorials/data/documentation/ios-ipados-release-notes/ios-ipados-27_1-release-notes.json"]: { status: 404, body: "" },
  ["https://developer.apple.com/tutorials/data/documentation/ios-ipados-release-notes/ios-ipados-27_2-release-notes.json"]: file("apple/notes/ios-ipados-27_2-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/ios-ipados-release-notes/ios-ipados-27_3-release-notes.json"]: file("apple/notes/ios-ipados-27_3-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/ios-ipados-release-notes/ios-ipados-27-release-notes.json"]: file("apple/notes/ios-ipados-27-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/macos-release-notes/macos-15_7-release-notes.json"]: { status: 404, body: "" },
  ["https://developer.apple.com/tutorials/data/documentation/macos-release-notes/macos-15_8-release-notes.json"]: { status: 404, body: "" },
  ["https://developer.apple.com/tutorials/data/documentation/macos-release-notes/macos-15-release-notes.json"]: file("apple/notes/macos-15-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/macos-release-notes/macos-26_6-release-notes.json"]: file("apple/notes/macos-26_6-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/macos-release-notes/macos-26_7-release-notes.json"]: { status: 404, body: "" },
  ["https://developer.apple.com/tutorials/data/documentation/macos-release-notes/macos-26-release-notes.json"]: file("apple/notes/macos-26-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/macos-release-notes/macos-27_2-release-notes.json"]: file("apple/notes/macos-27_2-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/macos-release-notes/macos-27_3-release-notes.json"]: file("apple/notes/macos-27_3-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/watchos-release-notes/watchos-26_6-release-notes.json"]: file("apple/notes/watchos-26_6-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/watchos-release-notes/watchos-27_0-release-notes.json"]: { status: 404, body: "" },
  ["https://developer.apple.com/tutorials/data/documentation/watchos-release-notes/watchos-27_2-release-notes.json"]: file("apple/notes/watchos-27_2-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/watchos-release-notes/watchos-27_3-release-notes.json"]: file("apple/notes/watchos-27_3-release-notes.json"),
  ["https://developer.apple.com/tutorials/data/documentation/watchos-release-notes/watchos-27-release-notes.json"]: file("apple/notes/watchos-27-release-notes.json"),
  ["https://support.apple.com/en-us/148171"]: file("apple/security/148171.html"),
  ["https://support.apple.com/en-us/148281"]: file("apple/security/148281.html"),
  ["https://support.apple.com/en-us/149034"]: file("apple/security/149034.html"),
  ["https://support.apple.com/en-us/149037"]: file("apple/security/149037.html"),
  ["https://support.apple.com/en-us/149042"]: file("apple/security/149042.html"),
  ["https://support.apple.com/en-us/149043"]: file("apple/security/149043.html"),
  ["https://support.apple.com/en-us/149227"]: file("apple/security/149227.html"),
  ["https://support.apple.com/en-us/149228"]: file("apple/security/149228.html"),
  ["https://support.apple.com/en-us/149229"]: file("apple/security/149229.html"),
  ["https://support.apple.com/en-us/149230"]: file("apple/security/149230.html"),
  ["https://support.apple.com/en-us/149521"]: file("apple/security/149521.html"),
  ["https://support.apple.com/en-us/149522"]: file("apple/security/149522.html"),
  ["https://support.apple.com/en-us/149523"]: file("apple/security/149523.html"),
  ["https://support.apple.com/en-us/149525"]: file("apple/security/149525.html"),
  ["https://support.apple.com/en-us/149715"]: file("apple/security/149715.html"),
  ["https://support.apple.com/en-us/149716"]: file("apple/security/149716.html"),
  ["https://support.apple.com/en-us/149718"]: file("apple/security/149718.html"),
  ["https://support.apple.com/en-us/149719"]: file("apple/security/149719.html"),
  ["https://support.apple.com/en-us/149720"]: file("apple/security/149720.html"),
  ["https://support.apple.com/en-us/149722"]: file("apple/security/149722.html"),
  ["https://support.apple.com/en-us/149723"]: file("apple/security/149723.html"),
  ["https://support.apple.com/en-us/150141"]: file("apple/security/150141.html"),
  ["https://support.apple.com/en-us/150142"]: file("apple/security/150142.html"),
  ["https://support.apple.com/en-us/150143"]: file("apple/security/150143.html"),
  ["https://support.apple.com/en-us/150144"]: file("apple/security/150144.html"),
  ["https://support.apple.com/en-us/150145"]: file("apple/security/150145.html"),
  ["https://support.apple.com/en-us/150147"]: file("apple/security/150147.html"),

}
const apple = (name: string, args: { os: string; os_version: string; model: string | null }, upstream = applePages, divergence?: string): Case => ({
  name: `apple, ${name}`,
  feed: 'apple',
  args,
  upstream,
  divergence,
})
const without = (url: string): Record<string, Reply> => {
  const { [url]: _, ...rest } = applePages
  return rest
}

const CASES: Case[] = [
  apple('a Mac three behind on its line, the next major out', { os: 'macos', os_version: '26.7.1 (25H120)', model: null }),
  apple('a Mac on an older minor, by its board', { os: 'macos', os_version: '26.6', model: 'J414sAP' }),
  apple('a Mac on the newest major', { os: 'macos', os_version: '27', model: null }, applePages,
    'Node drops a row whose title is a paragraph with a note beside it (macOS Golden Gate 27.0.1, no CVE entries); Rust lists it, as iosReleases does'),
  apple('a Mac two majors behind', { os: 'macos', os_version: '15.7', model: null }),
  apple('a current Mac', { os: 'macos', os_version: '27.3', model: null }),
  apple('a Mac, the table down', { os: 'macos', os_version: '26.7.1', model: null }, without(APPLE_TABLE)),
  apple('a Mac, the version feed down', { os: 'macos', os_version: '26.7.1', model: null }, without(APPLE_FEED)),
  apple('a Mac, a security page down', { os: 'macos', os_version: '26.7.1', model: null }, without('https://support.apple.com/en-us/150144')),
  apple('a phone one minor behind', { os: 'ios', os_version: '27.2', model: 'iPhone17,1' }),
  apple('a phone a major behind', { os: 'ios', os_version: '26.7.3 (23H131)', model: null }),
  apple('a phone, a security page down', { os: 'ios', os_version: '26.7.3', model: null }, without('https://support.apple.com/en-us/150141')),
  apple('a tablet on the older line', { os: 'ipados', os_version: '26.7.3', model: 'iPad11,1' }),
  apple('an old tablet', { os: 'ipados', os_version: '18.7.10', model: null }),
  apple('a watch', { os: 'watchos', os_version: '27', model: 'Watch7,1' }),
  apple('an older watch', { os: 'watchos', os_version: '26.6', model: null }),
  apple('a phone, the table down', { os: 'ios', os_version: '27.2', model: null }, without(APPLE_TABLE)),
  apple('a phone, the feed and notes down', { os: 'ios', os_version: '26.5', model: null },
    Object.fromEntries(Object.entries(applePages).filter(([u]) => u.startsWith('https://support.apple.com/')))),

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

  resolve('an A record', 'example.com', { [DOH('example.com')]: file('doh-example.com.json') }),
  resolve('a CNAME, then its A', 'www.github.com', { [DOH('www.github.com')]: file('doh-www.github.com.json') }),
  resolve('no such name', 'nothing.example.invalid', { [DOH('nothing.example.invalid')]: file('doh-nxdomain.json') }),
  resolve('1.1.1.1 down', 'example.com', { [DOH('example.com')]: down }),
  resolve('not JSON', 'example.com', { [DOH('example.com')]: { status: 200, body: '<html>' } }),
  resolve('an empty name', '', {}),

  notes('behind', '2026.50.4'),
  notes('newest', '2026.51.5'),
  notes('v-prefixed', 'v2026.50.4'),
  notes('not a release', '2025.1.0'),
  notes('unknown', null),
  notes('GitHub down', '2026.50.4', {}),

  profiles('a real account', [NOTCH], notch),
  profiles('none asked', [], {}),
  profiles('two accounts, in order', [JEB, NOTCH], { ...notch, ...jeb(session('jeb_', blob({ textures: { SKIN: { url: 'u', metadata: { model: 'slim' } }, CAPE: { url: 'c' } } }))) }),
  profiles('a bare uuid', [NOTCH.replaceAll('-', '')], notch),
  profiles('a classic skin, no cape', [JEB], jeb(session('jeb_', blob({ textures: { SKIN: { url: 'u' } } })))),
  profiles('a cape, no skin', [JEB], jeb(session('jeb_', blob({ textures: { CAPE: {} } })))),
  profiles('no textures property', [JEB], jeb(session('jeb_'))),
  profiles('textures that are no JSON', [JEB], jeb(session('jeb_', Buffer.from('{oops').toString('base64')))),
  profiles('textures that are no base64', [JEB], jeb(session('jeb_', '*** ***'))),
  profiles('textures, URL-safe and unpadded', [JEB], jeb(session('jeb_', blob({ textures: { SKIN: { metadata: { model: 'slim' } }, CAPE: 1 }, pad: '>>>???' }, 'base64url')))),
  profiles('textures broken by whitespace', [JEB], jeb(session('jeb_', blob({ textures: { SKIN: {} } }).replace(/(.{8})/g, '$1\n ')))),
  profiles('a null skin', [JEB], jeb(session('jeb_', blob({ textures: { SKIN: null, CAPE: {} } })))),
  profiles('a null metadata', [JEB], jeb(session('jeb_', blob({ textures: { SKIN: { metadata: null } } })))),
  profiles('textures that are a number', [JEB], jeb(session('jeb_', 7))),
  profiles('textures JSON that is null', [JEB], jeb(session('jeb_', blob(null)))),
  profiles('a name that is no string', [JEB], jeb(session(7, blob({ textures: {} })))),
  profiles('the session server down', [JEB], jeb(down)),
  profiles('the session server not found', [JEB], jeb({ status: 404, body: '' })),
  profiles('the session server empty', [JEB], jeb({ status: 204, body: '' })),
  profiles('the session server not JSON', [JEB], jeb({ status: 200, body: '<html>' })),
  profiles('crafthead down', [JEB], jeb(session('jeb_'), down)),
  profiles('crafthead not found', [JEB], jeb(session('jeb_'), { status: 404, body: 'x', headers: { 'content-type': 'image/png' } })),
  profiles('crafthead not a PNG', [JEB], jeb(session('jeb_'), face(png(300), 'text/html'))),
  profiles('crafthead with no type', [JEB], jeb(session('jeb_'), { status: 200, body: png(300) })),
  profiles('crafthead, a PNG with parameters', [JEB], jeb(session('jeb_'), face(png(300), 'image/png; charset=binary'))),
  profiles('a face of 64000 bytes', [JEB], jeb(session('jeb_'), face(png(64_000)))),
  profiles('a face of 64001 bytes', [JEB], jeb(session('jeb_'), face(png(64_001)))),
  profiles('neither answered', [JEB], {}),
  profiles('one of two answered', [NOTCH, JEB], notch),
  // A JSON null from the session server throws in loadProfile, so the whole
  // tab fails in Node; the reader gives the row with the face alone.
  profiles('the session server answers null', [JEB], jeb({ status: 200, body: 'null' }), 'a thinner row where Node throws'),
  // fetch follows crafthead's redirect; the reader follows none (crafthead
  // answers in place, checked 2026-12-19).
  profiles('crafthead redirects', [JEB], {
    ...jeb(session('jeb_'), { status: 302, body: '', headers: { location: 'https://crafthead.net/elsewhere' } }),
    'https://crafthead.net/elsewhere': face(),
  }, 'no redirect followed'),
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

// Apple's version feed is read with node:https over a pinned root
// (macos-releases.ts getPinned), not fetch: answered from the same replies.
;(https as unknown as { request: unknown }).request = (url: string, _opts: unknown, cb: (res: unknown) => void) => {
  const req = new EventEmitter() as EventEmitter & { end: () => void; destroy: (e: Error) => void }
  req.destroy = (e) => req.emit('error', e)
  req.end = () => {
    asked.push(`GET ${url}`)
    const reply = c.upstream[url]
    if (reply === undefined) {
      setImmediate(() => req.emit('error', new Error('connect ECONNREFUSED')))
      return
    }
    const body = reply.file !== undefined ? readFileSync(`${FIXTURES}/${reply.file}`) : Buffer.from(reply.body ?? '')
    const res = Object.assign(Readable.from([body]), { statusCode: reply.status })
    cb(res)
  }
  return req
}
syncBuiltinESMExports()

const args = c.args as Record<string, never>
let value: unknown
let thrown: string | undefined
try {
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
  case 'apple': {
    if (args.os === 'macos') {
      const { macosReleases } = await import('/tmp/app/src/lib/dashboard/macos-releases.ts')
      value = await macosReleases(args.os_version, args.model)
    } else {
      const { iosReleases } = await import('/tmp/app/src/lib/dashboard/ios-releases.ts')
      value = await iosReleases(args.os, args.os_version, args.model)
    }
    break
  }
  case 'registration': {
    const { rdap } = await import('/tmp/app/src/modules/network/data/dns-registration.ts')
    value = await rdap(args.domain)
    break
  }
  case 'lemonade': {
    const { lemonadeNotes } = await import('/tmp/app/src/host/providers/lemonade-release.ts')
    value = await lemonadeNotes(args.installed)
    break
  }
  case 'resolve': {
    const { resolvePublic } = await import('/tmp/app/src/modules/network/data/wireguard.ts')
    value = await resolvePublic(args.name)
    break
  }
  case 'profiles': {
    const { profileOf } = await import('/tmp/app/src/core/site/players.ts')
    value = { profiles: await Promise.all((args.uuids as string[]).map((u) => profileOf(u))) }
    break
  }
}
} catch (e) {
  // A collector that throws: the parity test expects no reply.
  value = null
  thrown = e instanceof Error ? e.message : String(e)
}
process.stdout.write(`${JSON.stringify({ ...c, now: NOW, asked, value, ...(thrown === undefined ? {} : { thrown }) })}\n`)
