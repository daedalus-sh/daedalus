// Records what Node's real TypeScript answers for the off-box list and its
// detail pages (core/offbox/{index,github-pages,vercel}.ts, with the real
// ghApp and listInstallationRepos of core/github-app.ts) on synthetic
// worlds, into offbox.json: [{op, case, input: {world, args}, output:
// {value, calls}}]. Run by record.sh in a throwaway node:24 with no network;
// the Rust replay (deploy/tests/offbox.rs) runs the same world through its
// host fake.
//
// Faked by module (registerHooks, matched on the resolved path): the token
// minter's files (the tokens are placeholders, `tok-owner` and `tok-<id>`),
// the app registry's names, Vercel's GETs (getJsonResult) and the icon
// probe. GitHub is a fake fetch keyed by installation and path. The clock is
// fake. `calls` is every GitHub and Vercel GET, sorted (Node asks in
// parallel; the order is not part of the answer).
import { registerHooks } from 'node:module'

type Reply = { status?: number; body?: unknown; timeout?: boolean }
type World = {
  now: number
  appNames: string[] | 'throw'
  owner: unknown
  others: unknown[]
  gh: Record<string, Reply>
  vercelToken: string
  vercel: Record<string, unknown>
  icons: Record<string, boolean>
}
type Fake = World & { calls: string[] }
const g = globalThis as unknown as { __w: Fake; daedalusOffbox?: Record<string, unknown> }
const f = () => g.__w

const mock = (code: string) => ({
  shortCircuit: true,
  url: 'data:text/javascript,' + encodeURIComponent(`const f = () => globalThis.__w;\n${code}`),
})
const MOCKS: Record<string, string> = {
  '/host/github-token.ts': `
    export async function readGithubInstallation() { return structuredClone(f().owner) }
    export async function readOtherInstallations() { return { available: true, stale: false, data: structuredClone(f().others) } }
    export function tokenUsable(s) { return typeof s.data.token === 'string' }
    export function usableToken(s) { return s.data.token ?? null }`,
  '/host/root.ts': `export async function runRoot() { return { outcome: 'done' } }`,
  '/host/contract/domains/site-doc.ts': `export async function readCommittedSite() { return { ok: false, reason: 'none' } }`,
  '/lib/repo/apps.ts': `
    export async function listAppNames() {
      if (f().appNames === 'throw') throw new Error('db down')
      return f().appNames
    }`,
  '/lib/http.ts': `
    export async function getJsonResult(url, init) {
      const path = url.slice('https://api.vercel.com'.length)
      if (init?.headers?.Authorization !== 'Bearer ' + f().vercelToken) throw new Error('wrong token')
      f().calls.push('vercel ' + path)
      return structuredClone(f().vercel[path] ?? { ok: false, reason: { status: 404, error: null } })
    }`,
  '/host/app-icon.ts': `
    export async function siteIcon(id, host) { return f().icons[id] ? { contentType: 'image/png' } : null }`,
}
registerHooks({
  resolve(specifier, context, next) {
    const r = next(specifier, context)
    for (const [suffix, code] of Object.entries(MOCKS)) {
      if (r.url.endsWith(suffix)) return mock(code)
    }
    return r
  },
})

globalThis.fetch = (async (url: string, init: RequestInit) => {
  const auth = new Headers(init.headers).get('Authorization') ?? ''
  const who = auth.replace('Bearer tok-', '')
  const path = String(url).slice('https://api.github.com'.length)
  f().calls.push(`gh ${who} ${path}`)
  const r = f().gh[`${who} ${path}`] ?? { status: 404, body: { message: 'Not Found' } }
  if (r.timeout) throw Object.assign(new Error('timed out'), { name: 'TimeoutError' })
  return new Response(JSON.stringify(r.body ?? null), { status: r.status ?? 200 })
}) as typeof fetch
const realNow = Date.now
Date.now = () => (g.__w ? f().now : realNow())
const RealDate = Date
globalThis.Date = class extends RealDate {
  constructor(...a: unknown[]) {
    super(...((a.length ? a : [Date.now()]) as []))
  }
} as DateConstructor

const A = '/w/app/src/'
const offbox = await import(A + 'core/offbox/index.ts')

// ── worlds ─────────────────────────────────────────────────────────────────
const NOW = Date.parse('2026-12-01T12:00:00.000Z')
const DAY = 86_400_000
const inst = (o: Record<string, unknown> = {}) => ({
  version: 1,
  state: 'ok',
  reason: null,
  installationId: 11,
  account: { login: 'octo', id: 1 },
  repositorySelection: 'all',
  token: 'tok-owner',
  expiresAt: '2026-12-01T13:00:00.000Z',
  missingPermissions: [],
  mintedAt: '2026-12-01T11:00:00.000Z',
  ...o,
})
const snap = (o: Record<string, unknown> = {}) => ({ available: true, stale: false, data: inst(o) })
let nextId = 1000
const repo = (owner: string, name: string, o: Record<string, unknown> = {}) => ({
  id: nextId++,
  name,
  full_name: `${owner}/${name}`,
  private: false,
  archived: false,
  default_branch: 'main',
  html_url: `https://github.com/${owner}/${name}`,
  description: null,
  has_pages: false,
  ...o,
})
const listing = (who: string, repos: unknown[], page = 1, total = repos.length) => ({
  [`${who} /installation/repositories?per_page=100&page=${page}`]: {
    status: 200,
    body: { total_count: total, repositories: repos },
  },
})
const ok = (value: unknown) => ({ ok: true, value })
const fail = (status: number | null, error: string | null = null) => ({ ok: false, reason: { status, error } })
const world = (o: Partial<World> = {}): Fake => ({
  now: NOW,
  appNames: [],
  owner: snap(),
  others: [],
  gh: {},
  vercelToken: '',
  vercel: {},
  icons: {},
  ...o,
  calls: [],
})

// GitHub Pages: the owner's repos, every branch of the row.
const ownerPages = (): Record<string, Reply> => ({
  ...listing('owner', [
    repo('octo', 'docs', { has_pages: true, description: 'The docs' }),
    repo('octo', 'blog', { has_pages: true }),
    repo('octo', 'old', { has_pages: true, archived: true }),
    repo('octo', 'api'),
    repo('octo', 'gone', { has_pages: true }),
    repo('octo', 'broken', { has_pages: true }),
    repo('octo', 'Plain', { has_pages: true, description: '' }),
    repo('octo', 'expired', { has_pages: true }),
    repo('octo', 'wf-none', { has_pages: true }),
    repo('elsewhere', 'thing', { has_pages: true }),
  ]),
  'owner /repos/elsewhere/thing/pages': { status: 200, body: { cname: 'thing.example.com', status: 'built' } },
  'owner /repos/octo/docs/pages': {
    status: 200,
    body: {
      html_url: 'https://docs.example.org/',
      cname: 'Docs.Example.org',
      status: 'built',
      build_type: 'legacy',
      https_enforced: true,
      https_certificate: { state: 'approved', expires_at: new Date(NOW + 10 * DAY).toISOString() },
    },
  },
  'owner /repos/octo/docs/pages/builds/latest': {
    status: 200,
    body: { status: 'built', commit: 'abc123', created_at: '2026-11-30T10:00:00Z' },
  },
  'owner /repos/octo/blog/pages': {
    status: 200,
    body: { html_url: 'https://octo.github.io/blog/', cname: null, status: null, build_type: 'workflow' },
  },
  'owner /repos/octo/blog/deployments?environment=github-pages&per_page=1': {
    status: 200,
    body: [{ id: 555, sha: 'def456', created_at: '2026-11-29T09:00:00Z' }],
  },
  'owner /repos/octo/blog/deployments/555/statuses?per_page=1': { status: 200, body: [{ state: 'in_progress' }] },
  'owner /repos/octo/broken/pages': { status: 500, body: { message: 'boom' } },
  'owner /repos/octo/Plain/pages': {
    status: 200,
    body: {
      html_url: 'https://octo.github.io:443/Plain',
      cname: 'plain.example.net',
      status: 'errored',
      https_enforced: false,
      https_certificate: { state: 'bad_authz', expires_at: null },
    },
  },
  'owner /repos/octo/expired/pages': {
    status: 200,
    body: {
      html_url: 'https://Expired.Example.io/',
      status: 'building',
      https_certificate: { state: 'dns_changed', expires_at: '2026-11-01' },
    },
  },
  'owner /repos/octo/wf-none/pages': {
    status: 200,
    body: { html_url: 'https://wfnone.example.io/', status: null, build_type: 'workflow' },
  },
})

// Vercel: a full-account token with one team.
const vercelFull = () => ({
  '/v2/user': ok({ user: { username: 'santi' } }),
  '/v2/teams?limit=50': ok({ teams: [{ id: 't1', slug: 'acme', name: 'Acme' }, { id: 't2' }] }),
  '/v10/projects?limit=100&teamId=t1': ok({
    projects: [
      {
        id: 'p1',
        name: 'shop',
        framework: 'nextjs',
        link: { type: 'github', org: 'acme', repo: 'shop' },
        targets: {
          production: {
            readyState: 'READY',
            createdAt: NOW - DAY + 0.7,
            alias: ['shop.vercel.app', 'Shop.Acme.com'],
            meta: { githubCommitSha: 'aaa111' },
          },
        },
        alias: [
          { domain: 'www.acme.com', target: 'PRODUCTION' },
          { domain: 'preview.acme.com', target: 'PREVIEW' },
          { domain: 'legacy.acme.com' },
        ],
      },
      { id: 'p2', name: 'paused-thing', paused: true, targets: { production: { readyState: 'ERROR' } } },
    ],
    pagination: { next: 1700000000000 },
  }),
  '/v10/projects?limit=100&from=1700000000000&teamId=t1': ok({
    projects: [
      { id: 'p3', name: 'docs-mirror', link: { type: 'github', org: 'octo', repo: 'Docs' }, targets: { production: { readyState: 'QUEUED', alias: ['docs.example.org'] } } },
      { id: 'p4', name: 'bare', link: { type: 'gitlab', org: 'x', repo: 'y' }, targets: null },
      { name: 'no-id' },
    ],
    pagination: { next: null },
  }),
  '/v10/projects?limit=100': ok({
    projects: [
      { id: 'p1', name: 'shop' },
      { id: 'p5', name: 'Zeta', link: { type: 'github', org: 'santi', repo: 'zeta' }, targets: { production: { readyState: 'CANCELED', createdAt: NOW } } },
    ],
  }),
  '/v9/projects/p1/domains?teamId=t1': ok({
    domains: [
      { name: 'shop.acme.com', verified: false },
      { name: 'www.acme.com', verified: true },
      { name: 'old.acme.com', redirect: 'www.acme.com' },
      { name: 'shop.vercel.app' },
    ],
  }),
  '/v6/domains/www.acme.com/config?teamId=t1': ok({ misconfigured: true }),
  '/v6/domains/shop.acme.com/config?teamId=t1': ok({ misconfigured: false }),
})

const gh = { 'owner /repos/santi/zeta': { status: 200, body: { description: 'Zeta, the site' } } }

type Case = { op: string; case: string; world: Fake; args?: unknown }
const cases: Case[] = [
  {
    op: 'list',
    case: 'nothing configured',
    world: world({ owner: { available: false, stale: false, data: inst({ state: 'not-installed', account: null, token: null, reason: null }) } }),
  },
  { op: 'list', case: 'owner pages', world: world({ gh: ownerPages(), appNames: ['docs-example-org-x', 'plain-example-net'] }) },
  { op: 'list', case: 'pages not accepted', world: world({ owner: snap({ missingPermissions: ['pages', 'actions'] }) }) },
  {
    op: 'list',
    case: 'owner unusable',
    world: world({ owner: { available: true, stale: false, data: inst({ state: 'error', reason: 'the minter failed', account: { login: 'octo', id: 1 } }) } }),
  },
  {
    op: 'list',
    case: 'other installations',
    world: world({
      owner: snap({ account: null }),
      others: [
        inst({ installationId: 22, account: { login: 'Org', id: 2 }, token: 'tok-22' }),
        inst({ installationId: 33, account: { login: 'stranger', id: 3 }, state: 'untrusted', token: null }),
        inst({ installationId: 44, account: { login: 'broken', id: 4 }, state: 'error', reason: 'token revoked', token: null }),
        inst({ installationId: 55, account: null, state: 'error', token: null }),
        inst({ installationId: null, account: null, state: 'ok', token: null }),
        inst({ installationId: 66, account: { login: 'tokenless', id: 6 }, token: null }),
      ],
      gh: {
        ...listing('owner', []),
        ...listing('22', [repo('Org', 'site', { has_pages: true, description: 'Org site' })]),
        '22 /repos/Org/site/pages': { status: 200, body: { cname: 'org.example.com', status: 'built', https_enforced: true } },
        '22 /repos/Org/site/pages/builds/latest': { status: 404, body: { message: 'Not Found' } },
      },
    }),
  },
  { op: 'list', case: 'repo list times out', world: world({ gh: { 'owner /installation/repositories?per_page=100&page=1': { timeout: true } } }) },
  {
    op: 'list',
    case: 'repo list paginates',
    world: world({
      gh: {
        ...listing('owner', Array.from({ length: 100 }, (_, i) => repo('octo', `r${i}`)), 1, 101),
        ...listing('owner', [repo('octo', 'last', { has_pages: true })], 2, 101),
        'owner /repos/octo/last/pages': { status: 200, body: { html_url: 'https://octo.github.io/last/', status: 'built' } },
      },
    }),
  },
  { op: 'list', case: 'vercel full', world: world({ owner: snap({ missingPermissions: ['pages'] }), vercelToken: 'vt', vercel: vercelFull(), gh }) },
  {
    op: 'list',
    case: 'pages and vercel',
    world: world({ vercelToken: 'vt', vercel: vercelFull(), gh: { ...ownerPages(), ...gh }, appNames: 'throw' }),
  },
  {
    op: 'list',
    case: 'vercel scoped token',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      vercel: {
        '/v2/user': fail(403),
        '/v2/teams?limit=50': fail(403),
        '/v10/projects?limit=1': ok({ projects: [] }),
        '/v10/projects?limit=100': ok({ projects: [{ id: 'q1', accountId: 'team_9', name: 'scoped-app', targets: { production: { readyState: 'BUILDING' } } }] }),
        '/v2/teams/team_9': ok({ slug: 'nine', name: 'Nine' }),
      },
    }),
  },
  {
    op: 'list',
    case: 'vercel scoped token, no team',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      vercel: {
        '/v2/user': fail(403),
        '/v2/teams?limit=50': fail(403),
        '/v10/projects?limit=1': ok({ projects: [] }),
        '/v10/projects?limit=100': ok({ projects: [{ id: 'q1', name: 'lonely' }] }),
      },
    }),
  },
  {
    op: 'list',
    case: 'vercel token refused',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      vercel: { '/v2/user': fail(401), '/v2/teams?limit=50': fail(401), '/v10/projects?limit=1': fail(401) },
    }),
  },
  {
    op: 'list',
    case: 'vercel unreachable',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      vercel: { '/v2/user': fail(null, 'timeout'), '/v2/teams?limit=50': fail(null, 'timeout'), '/v10/projects?limit=1': fail(500) },
    }),
  },
  {
    op: 'list',
    case: 'vercel team token, personal refused',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      vercel: {
        '/v2/user': ok({ user: { username: 'santi' } }),
        '/v2/teams?limit=50': ok({ teams: [{ id: 't1', slug: 'acme' }, { id: 't3', slug: 'busy', name: 'Busy' }] }),
        '/v10/projects?limit=100&teamId=t1': ok({ projects: [{ id: 'p9', name: 'nine', targets: { production: { alias: ['Nine.Example.com', 'nine.vercel.app'] } } }] }),
        '/v10/projects?limit=100&teamId=t3': fail(429),
        '/v10/projects?limit=100': fail(403),
      },
    }),
  },
  {
    op: 'list',
    case: 'vercel answers null',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      vercel: { '/v2/user': ok(null), '/v2/teams?limit=50': ok({ teams: [] }) },
    }),
  },
  {
    op: 'list',
    case: 'names sort as Node',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      vercel: {
        '/v2/user': ok({ user: { username: 'santi' } }),
        '/v2/teams?limit=50': ok({}),
        '/v10/projects?limit=100': ok({
          projects: ['Zeta', 'alpha', 'beta-site', 'beta_site', 'Beta', 'beta', '_x', '10x', '9x', 'a.b'].map((name, i) => ({ id: `s${i}`, name })),
        }),
      },
    }),
  },
  // ── the detail page and offbox.get ────────────────────────────────────────
  { op: 'detail', case: 'pages legacy', world: world({ gh: { ...ownerPages(), 'owner /repos/octo/docs/pages/builds?per_page=8': { status: 200, body: [{ status: 'built', commit: 'abc', created_at: '2026-11-30T10:00:00Z' }, { status: null, created_at: '2026-11-29T10:00:00Z' }, { commit: 'x' }] } } }), args: 'docs-example-org' },
  {
    op: 'detail',
    case: 'pages workflow',
    world: world({
      gh: {
        ...ownerPages(),
        'owner /repos/octo/blog/deployments?environment=github-pages&per_page=8': { status: 200, body: [{ id: 1, sha: 's1', created_at: '2026-11-29T09:00:00Z' }, { id: 2, created_at: null }] },
        'owner /repos/octo/blog/pages': { status: 200, body: { html_url: 'https://octo.github.io/blog/', status: null, build_type: 'workflow', source: { branch: 'gh-pages' }, https_enforced: true, https_certificate: { state: 'approved', expires_at: '2027-01-01T00:00:00Z' } } },
      },
    }),
    args: 'octo-github-io',
  },
  { op: 'detail', case: 'pages repo of another owner', world: world({ gh: ownerPages() }), args: 'thing-example-com' },
  { op: 'detail', case: 'pages no source', world: world({ gh: ownerPages() }), args: 'expired-example-io' },
  { op: 'detail', case: 'unknown id', world: world({ gh: ownerPages() }), args: 'nope' },
  {
    op: 'detail',
    case: 'vercel project',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      gh,
      vercel: {
        ...vercelFull(),
        '/v9/projects/shop?teamId=t1': ok({ id: 'p1', name: 'shop', framework: 'nextjs', webAnalytics: { enabledAt: 1700000000000 } }),
        '/v6/deployments?projectId=p1&limit=10&teamId=t1': ok({
          deployments: [
            { created: NOW - 3600_000, readyState: 'READY', target: 'production', url: 'shop-abc.vercel.app', inspectorUrl: 'https://vercel.com/i/1', meta: { githubCommitSha: 'aaa', githubCommitMessage: 'Fix: the cart' } },
            { created: 'soon', state: 'BUILDING' },
          ],
        }),
        [`/v1/security/firewall/events/summary?projectId=p1&startTimestamp=${NOW - DAY}&endTimestamp=${NOW}&teamId=t1`]: ok({ total: 12, blockingIps: 2, challengingIps: 1.5, byAction: { deny: 10, challenge: 'x', log: 2 } }),
        [`/v1/query/web-analytics/visits/count?projectId=p1&since=${NOW - 7 * DAY}&until=${NOW}&teamId=t1`]: ok({ data: { pageviews: 120, visitors: 40 } }),
        [`/v1/query/web-analytics/visits/count?projectId=p1&since=${NOW - 30 * DAY}&until=${NOW}&teamId=t1`]: fail(403),
      },
    }),
    args: 'shop-acme-com',
  },
  {
    op: 'detail',
    case: 'vercel project, quiet',
    world: world({
      owner: snap({ missingPermissions: ['pages'] }),
      vercelToken: 'vt',
      gh,
      vercel: {
        ...vercelFull(),
        '/v9/projects/Zeta?teamId=t1': fail(404),
        '/v9/projects/Zeta': ok({ id: 'p5', name: 'Zeta', webAnalytics: { disabledAt: 1 } }),
      },
    }),
    args: 'zeta-vercel-app',
  },
  {
    op: 'detail',
    case: 'vercel project gone',
    world: world({ owner: snap({ missingPermissions: ['pages'] }), vercelToken: 'vt', gh, vercel: vercelFull() }),
    args: 'zeta-vercel-app',
  },
  // ── registry.offbox_site ─────────────────────────────────────────────────
  { op: 'site', case: 'with icon', world: world({ gh: ownerPages(), icons: { 'docs-example-org': true } }), args: 'docs-example-org' },
  { op: 'site', case: 'no icon', world: world({ gh: ownerPages() }), args: 'docs-example-org' },
  { op: 'site', case: 'unknown', world: world({ gh: ownerPages() }), args: 'nope' },
]

const reset = () => Object.assign(g.daedalusOffbox ?? {}, { value: null, at: 0, running: null })
const out: unknown[] = []
for (const c of cases) {
  reset()
  g.__w = c.world
  const input = { world: structuredClone(c.world), args: c.args ?? null }
  const ctx = { secret: (k: string) => (k === 'VERCEL_API_TOKEN' ? f().vercelToken : ''), env: () => undefined }
  let value: unknown
  if (c.op === 'list') value = await offbox.offbox(ctx)
  else if (c.op === 'detail') value = await offbox.offboxDetail(ctx, c.args as string)
  else {
    // fetchOffboxSite's handler, around the same two calls.
    const { siteIcon } = await import(A + 'host/app-icon.ts')
    const site = await offbox.findExternalApp(ctx, c.args as string)
    value = site === null ? null : { ...site, hasIcon: (await siteIcon(site.id, site.host)) !== null }
  }
  out.push({ op: c.op, case: c.case, input, output: { value, calls: [...f().calls].sort() } })
}

// The cache: served while fresh, served stale while a refresh runs.
{
  reset()
  g.__w = world({ gh: ownerPages() })
  const ctx = { secret: () => '', env: () => undefined }
  const input = { world: structuredClone(g.__w), args: null }
  const ids = async () => (await offbox.offbox(ctx)).sites.map((s: { id: string }) => s.id)
  const steps: unknown[] = []
  steps.push(await ids())
  g.__w.gh['owner /repos/octo/docs/pages'] = { status: 404 }
  g.__w.now = NOW + 4 * 60_000
  steps.push(await ids())
  g.__w.now = NOW + 6 * 60_000
  steps.push(await ids())
  await new Promise((r) => setTimeout(r, 50))
  steps.push(await ids())
  out.push({ op: 'cache', case: 'stale while refreshing', input, output: { value: steps, calls: [] } })
}
for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
