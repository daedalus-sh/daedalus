// What Node answers for `updates.changelog` and `updates.nixos_release`,
// recorded for the Rust parity tests (agent/edge/src/feed/live/tests.rs and
// agent/src/service/web/feeds.rs). Run by feeds.sh, one case per process so
// that no case sees another's cache; never by hand.
//
// The code under test is the app's own: loadUpdateNotes with the real
// manualPins, imageVersion and image labels reading feeds/export and
// feeds/labels.json, versionGap and commitsSince, and nixosRelease over
// siteIdentity. Only the outside is replaced: `fetch` answers from the
// replies recorded below (an unrecorded URL is a network failure), the
// clock is fixed, and image-repos' Vite-only module glob is the same table
// built here (feeds.sh says how).
import { readdirSync, readFileSync } from 'node:fs'

const NOW = '2026-11-16T09:30:00.000Z'
const REQUEST_ID = '5f0c8a52-3c5e-4a43-9f3b-0d6f2a1b7e90'
const FIXTURES = '/w/agent/edge/src/feed/fixtures/feeds'

type Reply = { status: number; headers?: Record<string, string>; body: string }
type Case = {
  name: string
  op: 'notes' | 'nixos'
  container?: string
  /** Where EXPORT_DIR points, under FIXTURES; `absent` is a missing directory. */
  site?: string
  upstream: Record<string, Reply>
  /** Node's value differs from Rust's on purpose (see feeds.rs). */
  divergence?: string
}

// ── recorded upstream replies ─────────────────────────────────────────────

const json = (body: unknown, status = 200): Reply => ({ status, body: JSON.stringify(body) })
const down: Reply = { status: 503, body: '' }
const quota: Reply = {
  status: 403,
  headers: { 'x-ratelimit-remaining': '0', 'x-ratelimit-reset': '1763289000' },
  body: '{"message":"API rate limit exceeded"}',
}
const missing: Reply = { status: 404, body: '{"message":"Not Found"}' }

const BODIES = [
  '## What\'s Changed\n* Fix the **thing** by @someone in https://github.com/o/r/pull/1\n* Add `flag` <br> support\n\n## New Contributors\n* @new made their first contribution',
  '### Bug fixes\r\n- one\r\n  - nested\r\n- two &amp; three\r\n\r\n**Full Changelog**: https://github.com/o/r/compare/v1...v2',
  '',
  '<!-- hidden -->\n# Big release\n\nIntro paragraph with [a link](https://example.org) and _emphasis_.\n\n## Features\n' +
    Array.from({ length: 14 }, (_, i) => `- Feature ${i} — ünïcödé ✓`).join('\n'),
  'Plain text only, no headings at all.\nSecond line.',
]

type Rel = { tag: string; name?: string | null; prerelease?: boolean; draft?: boolean; date?: string | null }
function releases(webRepo: string, rows: Rel[]): Reply {
  return json(
    rows.map((r, i) => ({
      url: 'https://api.example/ignored',
      id: 1000 + i,
      tag_name: r.tag,
      name: r.name === undefined ? r.tag : r.name,
      html_url: `${webRepo}/releases/tag/${r.tag.replace('@', '%40')}`,
      body: BODIES[i % BODIES.length],
      published_at: r.date === undefined ? `2026-${String(10 - (i % 9)).padStart(2, '0')}-0${(i % 9) + 1}T12:00:00Z` : r.date,
      draft: r.draft ?? false,
      prerelease: r.prerelease ?? false,
      assets: [],
    })),
  )
}
const gh = (repo: string) => `https://api.github.com/repos/${repo}/releases?per_page=60`
const tagsOf = (repo: string) => `https://api.github.com/repos/${repo}/tags?per_page=60`
const tagList = (names: string[]): Reply =>
  json(names.map((name) => ({ name, commit: { sha: 'a'.repeat(40), url: 'https://api.example/ignored' } })))
const PYTHON = 'https://www.python.org/api/v2/downloads/release/?is_published=true'
const py = (name: string, extra: Record<string, unknown> = {}) => ({
  name,
  slug: name.toLowerCase().replace(/[ .]/g, (c) => (c === ' ' ? '-' : '')),
  version: 3,
  is_published: true,
  is_latest: false,
  release_date: '2026-10-07T13:00:00Z',
  pre_release: false,
  release_page: null,
  release_notes_url: 'https://docs.python.org/release/x/whatsnew/changelog.html',
  show_on_download_page: true,
  resource_uri: 'https://www.python.org/api/v2/downloads/release/1/',
  ...extra,
})
// Unordered, as python.org answers it.
const pythonList = json([
  py('Python 3.13.9'),
  py('Python 3.15.1', { release_date: '2026-12-02T10:00:00Z' }),
  py('Python install manager 25.0'),
  py('Python 3.14.11'),
  py('Python 3.15.0a1', { pre_release: true }),
  py('Python 3.14.12', { release_date: '2026-12-02T09:00:00Z' }),
  py('Python 3.16.0', { is_published: false }),
  py('Python 3.15.0', { release_date: null }),
  py('Python 2.7.18'),
])
const vendorFile = (name: string): Reply => ({
  status: 200,
  body: readFileSync(`/w/agent/edge/src/feed/fixtures/vendors/${name}`, 'utf8'),
})
const PG = 'https://www.postgresql.org'
const web = (repo: string) => `https://github.com/${repo}`

const grafanaList = releases(web('grafana/grafana'), [
  { tag: 'v13.0.0' },
  { tag: 'v12.3.0-beta.1', prerelease: true },
  { tag: 'v12.2.0' },
  { tag: 'v12.2.0-draft', draft: true },
  { tag: 'v12.1.1', name: null, date: null },
  { tag: 'nightly' },
  { tag: 'v12.1.0' },
  { tag: 'v12.0.2' },
  { tag: 'v11.6.1' },
])
const lokiList = releases(
  web('grafana/loki'),
  Array.from({ length: 45 }, (_, i) => ({ tag: `v3.${44 - i}.0` })),
)
const searxCompare = json({
  status: 'ahead',
  ahead_by: 300,
  behind_by: 0,
  total_commits: 300,
  base_commit: { sha: '0123456', commit: { author: { date: '2026-10-30T08:00:00Z' } } },
  commits: [
    {
      sha: '1111111111111111111111111111111111111111',
      html_url: 'https://github.com/searxng/searxng/commit/1111111111111111111111111111111111111111',
      commit: { author: { date: '2026-11-01T10:00:00Z' }, message: 'First change\n\nDiscard this body' },
    },
    { sha: '2222222222222222222222222222222222222222', commit: { message: '' } },
    { commit: { author: {}, message: 'No sha\r\nsecond' } },
  ],
})
const pgCompare = json({
  ahead_by: 1,
  base_commit: { commit: { author: { date: null } } },
  commits: [
    {
      sha: '3333333333333333333333333333333333333333',
      html_url: 'https://github.com/BerriAI/litellm-pgvector/commit/3333333333333333333333333333333333333333',
      commit: { author: { date: '2026-11-12T00:00:00Z' }, message: 'Bump' },
    },
  ],
})
const hermesList = releases(web('NousResearch/hermes-agent'), [
  { tag: 'v0.21.7', name: 'Hermes Agent v0.21.7' },
  { tag: 'v0.21.6', name: 'Hermes Agent v0.21.6' },
  { tag: 'v2026.11.3', name: 'Hermes Agent v0.21.5 (v2026.11.3)' },
  { tag: 'v2026.10.20', name: 'Hermes Agent v0.21.4 (v2026.10.20)' },
])
const n8nList = releases(web('n8n-io/n8n'), [
  { tag: 'n8n@2.1.0' },
  { tag: 'n8n@1.102.0' },
  { tag: 'n8n@1.101.1', prerelease: true },
  { tag: 'n8n@1.100.0' },
])
const nodeList = releases(web('nodejs/node'), [
  { tag: 'v27.0.0' },
  { tag: 'v26.16.0' },
  { tag: 'v26.15.0' },
  { tag: 'v24.11.0' },
])

// ── the cases ─────────────────────────────────────────────────────────────

const notes = (name: string, container: string, upstream: Record<string, Reply>, divergence?: string): Case => ({
  name,
  op: 'notes',
  container,
  upstream,
  ...(divergence === undefined ? {} : { divergence }),
})

const CYCLES = 'https://endoflife.date/api/nixos.json'
const BRANCH = (b: string) => `https://api.github.com/repos/NixOS/nixpkgs/branches/${b}`
const COMPARE = (a: string, b: string) => `https://api.github.com/repos/NixOS/nixpkgs/compare/${a}...${b}?per_page=1`
const NOTES = (r: string) =>
  `https://raw.githubusercontent.com/NixOS/nixpkgs/nixos-${r}/nixos/doc/manual/release-notes/rl-${r.replace('.', '')}.section.md`
const HEAD = 'cccccccccccccccccccccccccccccccccccccccc'
const cycles = json([
  { cycle: '26.11', codename: 'Yarara', releaseDate: '2026-11-30', eol: '2027-06-30', lts: false },
  { cycle: '26.05', codename: 'Yarara', releaseDate: '2026-05-31', eol: '2026-12-31', lts: false },
  { cycle: '25.11', codename: 'Xantusia', releaseDate: '2025-11-30', eol: '2026-06-30' },
  { cycle: '25.05', codename: 'Warbler', releaseDate: '2025-05-23', eol: false },
  { cycle: '', codename: 'blank' },
  { cycle: 24.11, releaseDate: '2024-11-30', eol: '2025-06-30' },
  { cycle: '24.05', releaseDate: null, eol: '2025-02-30' },
  'not an object',
])
const head = (sha: string) =>
  json({ name: 'x', commit: { sha, commit: { committer: { date: '2026-11-15T21:04:05Z' } } } })
const MANUAL = `# Release 26.05 ("Yarara", 2026.05/??) {#sec-release-26.05}

<!-- To avoid merge conflicts, consider adding your item at an arbitrary place in the list instead. -->

## Highlights {#sec-release-26.05-highlights}

- The default kernel is now 6.18, with [](#opt-boot.kernelPackages) unchanged.
  Read the [kernel notes](https://kernel.org) for \`linux\` **details**.

- Item with _emphasis_ and snake_case_name kept.
  - nested bullet dropped
  continuation after nested is ignored

- A sentence first. For example:

  \`\`\`nix
  services.foo.enable = true;
  - not an item
  \`\`\`

- ${'Long '.repeat(90)}end.
- Ünïcödé 🎉 item with <!-- inline comment --> text.

## Backward Incompatibilities {#sec-release-26.05-incompatibilities}

${Array.from({ length: 13 }, (_, i) => `- Change number ${i}.`).join('\n')}

##   Other notable changes

- Final item with \`code\` and [link](x)
* star bullets are not items

## Empty {#sec-empty}

Just a paragraph.
`
const MANUAL_OLD = `# Release 25.11

## Highlights

- Old highlight one.
- Old highlight two, ending with a colon:
`

const nixos = (name: string, upstream: Record<string, Reply>, site = 'export'): Case => ({
  name,
  op: 'nixos',
  site,
  upstream,
})
const nixosOk = {
  [CYCLES]: cycles,
  [BRANCH('nixos-25.11')]: head(HEAD),
  [COMPARE('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', HEAD)]: json({ ahead_by: 42, total_commits: 42 }),
  [NOTES('26.05')]: { status: 200, body: MANUAL },
  [NOTES('25.11')]: { status: 200, body: MANUAL_OLD },
}

const CASES: Case[] = [
  notes('release list', 'grafana', { [gh('grafana/grafana')]: grafanaList }),
  notes('release list unavailable', 'grafana', { [gh('grafana/grafana')]: down }),
  notes('release list over quota', 'grafana', { [gh('grafana/grafana')]: quota }),
  notes('release list not json', 'grafana', { [gh('grafana/grafana')]: { status: 200, body: '<html>' } }),
  notes('release list empty', 'grafana', { [gh('grafana/grafana')]: json([]) }),
  notes('pinned, but named by no feed', 'grafana-old', {}),
  notes('two pages, more than eight behind', 'loki', { [gh('grafana/loki')]: lokiList }),
  notes('forge release list', 'garage', {
    'https://git.deuxfleurs.fr/api/v1/repos/Deuxfleurs/garage/releases?limit=50': releases(
      'https://git.deuxfleurs.fr/Deuxfleurs/garage',
      [{ tag: 'v2.1.0' }, { tag: 'v2.0.0' }, { tag: 'v1.3.0' }],
    ),
  }),
  notes('forge unavailable', 'garage', {}),
  notes('branch comparison', 'searxng', {
    'https://api.github.com/repos/searxng/searxng/compare/0123456...master': searxCompare,
  }),
  notes('branch comparison refused', 'searxng', {
    'https://api.github.com/repos/searxng/searxng/compare/0123456...master': missing,
  }),
  notes('branch with no revision', 'gluetun', {}),
  notes('release named by its title', 'hermes-agent', {
    [gh('NousResearch/hermes-agent')]: hermesList,
  }),
  notes('release title not found', 'hermes-agent', {
    [gh('NousResearch/hermes-agent')]: releases(web('NousResearch/hermes-agent'), [
      { tag: 'v0.21.7', name: 'Hermes Agent v0.21.7' },
    ]),
  }),
  notes('scoped tags, same major', 'n8n', { [gh('n8n-io/n8n')]: n8nList }),
  notes('unknown version, newest notes', 'immich-postgres', {
    [gh('immich-app/base-images')]: releases(web('immich-app/base-images'), [
      { tag: 'v1.2.0' },
      { tag: 'v1.1.0' },
    ]),
  }),
  notes('channel pin', 'alloy', {}),
  notes('refined by the build config', 'nextcloud-redis', {
    [gh('redis/redis')]: releases(web('redis/redis'), [{ tag: '8.4.0' }, { tag: '8.2.3' }, { tag: '8.2.2' }]),
  }),
  notes('version from the label, revision cut', 'bazarr', {
    [gh('morpheus65535/bazarr')]: releases(web('morpheus65535/bazarr'), [{ tag: 'v1.5.3' }, { tag: 'v1.5.2' }]),
  }),
  notes('two-segment tags', 'jellyfin', {
    [gh('jellyfin/jellyfin')]: releases(web('jellyfin/jellyfin'), [{ tag: 'v10.12' }, { tag: 'v10.11.3' }, { tag: 'v10.11.2' }]),
  }),
  notes('build-number tags', 'radarr', {
    [gh('Radarr/Radarr')]: releases(web('Radarr/Radarr'), [{ tag: 'v6.1.0.10400' }, { tag: 'v6.0.4.10291' }]),
  }),
  notes('not in the catalog', 'not-in-catalog', {}),
  notes('manual pin, explicit upstream, suffixed version', 'node-base', { [gh('nodejs/node')]: nodeList }),
  notes('manual pin, explicit upstream', 'catatonit', {
    [gh('openSUSE/catatonit')]: releases(web('openSUSE/catatonit'), [{ tag: 'v0.2.2' }, { tag: 'v0.2.1' }]),
  }),
  notes('manual pin, explicit branch', 'pgvector-src', {
    'https://api.github.com/repos/BerriAI/litellm-pgvector/compare/5bd8f3ab1fa9129e758a2c4b17ba1c6f3047ba24...main':
      pgCompare,
  }),
  notes('manual pin borrowing a release binding', 'grafana-base', { [gh('grafana/grafana')]: grafanaList }),
  notes('manual pin borrowing a branch binding', 'searxng-base', {
    'https://api.github.com/repos/searxng/searxng/compare/0123456...master': searxCompare,
  }),
  notes('manual pin with no source', 'orphan', {}),
  notes('manual pin, python.org', 'python-base', { [PYTHON]: pythonList }),
  notes('manual pin, python.org down', 'python-base', { [PYTHON]: down }),
  notes('manual pin, GitHub tags', 'pgvector-tag', {
    [tagsOf('pgvector/pgvector')]: tagList(['v0.8.8', 'v0.8.7', 'v0.8.6', 'v0.8.5', 'latest']),
  }),
  notes('manual pin, GitHub tags down', 'pgvector-tag', { [tagsOf('pgvector/pgvector')]: quota }),
  // From 18.6: the reader drops a minor the next one's notes say was never
  // released (vendors.mts records that divergence on 18.5), Node does not.
  notes('manual pin, postgresql.org', 'pg-base', {
    [`${PG}/versions.json`]: vendorFile('pg-versions.json'),
    [`${PG}/docs/release/18.7/`]: vendorFile('pg-18.7.html'),
    [`${PG}/docs/release/18.6/`]: vendorFile('pg-18.6.html'),
  }),
  notes('manual pin, postgresql.org down', 'pg-base', {}),
  notes('manual pin borrowing nothing', 'uncurated-base', {}),
  notes('manual id shadows a container', 'loki', { [gh('grafana/loki')]: lokiList }),
  notes('image label source', 'labelled', {
    [gh('example-org/example-tool')]: releases(web('example-org/example-tool'), [{ tag: 'v1.5.0' }]),
  }, 'label'),
  nixos('nixos, every source answers', nixosOk),
  nixos('nixos, running the newest release', {
    [CYCLES]: cycles,
    [BRANCH('nixos-26.05')]: head('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb'),
    [NOTES('26.05')]: { status: 200, body: MANUAL },
  }, 'site-current'),
  nixos('nixos, calendar unavailable', { ...nixosOk, [CYCLES]: down }),
  nixos('nixos, calendar not a list', { ...nixosOk, [CYCLES]: json({ cycle: '25.11' }) }),
  nixos('nixos, branch unavailable', { ...nixosOk, [BRANCH('nixos-25.11')]: quota }),
  nixos('nixos, comparison unavailable', {
    ...nixosOk,
    [COMPARE('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', HEAD)]: down,
  }),
  nixos('nixos, a manual missing', { ...nixosOk, [NOTES('26.05')]: missing }),
  nixos('nixos, no locked revision', nixosOk, 'site-norev'),
  nixos('nixos, release unknown', nixosOk, 'site-blank'),
  nixos('nixos, no export', nixosOk, 'absent'),
  nixos('nixos, calendar row null', { ...nixosOk, [CYCLES]: json([null]) }),
]

// ── one case ──────────────────────────────────────────────────────────────

const arg = process.argv[2]
if (arg === '--list') {
  process.stdout.write(`${CASES.map((_, i) => i).join('\n')}\n`)
  process.exit(0)
}
const c = CASES[Number(arg)]
if (c === undefined) throw new Error(`no case ${arg}`)

process.env.EXPORT_DIR = `${FIXTURES}/${c.site ?? 'export'}`
process.env.IMAGE_LABELS_PATH = `${FIXTURES}/labels.json`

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
globalThis.fetch = (async (input: string | URL) => {
  const url = String(input)
  asked.push(url)
  const reply = c.upstream[url]
  if (reply === undefined) throw new TypeError('fetch failed')
  return new Response(reply.body === '' ? null : reply.body, {
    status: reply.status,
    headers: reply.headers,
  })
}) as typeof fetch

// image-repos' `import.meta.glob('../../modules/*/releases.ts', { eager, import: 'releases' })`.
const modules = readdirSync('/tmp/app/src/modules').sort()
const table: Record<string, unknown> = {}
for (const m of modules) {
  try {
    table[`../../modules/${m}/releases.ts`] = (await import(`/tmp/app/src/modules/${m}/releases.ts`)).releases
  } catch (e) {
    if ((e as { code?: string }).code !== 'ERR_MODULE_NOT_FOUND') throw e
  }
}
;(globalThis as Record<string, unknown>).__moduleReleases = table

// The request the controller sends the reader, from the same local reads
// loadUpdateNotes and nixosRelease make (feeds.rs builds it the same way).
let query: unknown = null
if (c.op === 'notes') {
  const container = c.container as string
  const { manualPins } = await import('/tmp/app/src/host/contract/domains/images.ts')
  const { imageVersion } = await import('/tmp/app/src/lib/dashboard/images.ts')
  const pin = (await manualPins())[container]
  if (pin === undefined) {
    const { version, revision } = await imageVersion(container)
    query = { container, version, revision, manual: null }
  } else {
    const revision =
      pin.upstream !== null ? pin.version : (await imageVersion(pin.containers[0] ?? container)).revision
    const { upstream, branch, containers, version } = pin
    query = { container, version, revision, manual: { upstream, branch, containers, version } }
  }
} else {
  const { siteIdentity } = await import('/tmp/app/src/host/contract/domains/site.ts')
  const { release, revision } = (await siteIdentity()).data.nixos
  query = release === '' ? null : { release, revision }
}

let value: unknown
let error = false
try {
  if (c.op === 'notes') {
    const { loadUpdateNotes } = await import('/tmp/app/src/lib/dashboard/update-rows.ts')
    value = await loadUpdateNotes(c.container as string)
  } else {
    const { nixosRelease } = await import('/tmp/app/src/core/settings/nixos.ts')
    const { siteIdentity } = await import('/tmp/app/src/host/contract/domains/site.ts')
    value = await nixosRelease((await siteIdentity()).data.nixos)
  }
} catch {
  error = true
  value = null
}
// dispatch.ts invoke: Response.json({ version: 1, requestId, value: value ?? null })
const reply = error ? null : JSON.stringify({ version: 1, requestId: REQUEST_ID, value: value ?? null })
process.stdout.write(
  `${JSON.stringify({
    ...c,
    query,
    asked,
    now: NOW,
    requestId: REQUEST_ID,
    value: error ? null : JSON.stringify(value),
    reply,
  })}\n`,
)
