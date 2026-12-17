// Records host/app-icon.ts (appIcon, siteIcon) over a faked fetch, the
// workspace-icon export's iconPlan and writeIcons (host/workspace-icons.ts)
// over a scratch directory, and the screenshot routes' name rules
// (isAppName, RUN_ID, and api.shot-run's SHOT_FILE, which the route does not
// export and is copied here), into icons.json:
// [{op, case, input: {args}, output: {value}}]. Bodies travel as hex.
// The Rust replay is deploy/tests/icons.rs.
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

type Entry = { status: number; body: string } | 'throw'
let table: Record<string, Entry> = {}
globalThis.fetch = (async (url: string) => {
  const e = table[String(url)]
  if (e === undefined || e === 'throw') throw new Error('unreachable')
  return new Response(Buffer.from(e.body, 'hex'), { status: e.status })
}) as typeof fetch

const icon = await import('/w/app/src/host/app-icon.ts')
const ws = await import('/w/app/src/host/workspace-icons.ts')
const { isAppName } = await import('/w/app/src/lib/hostname.ts')
const { RUN_ID } = await import('/w/app/src/lib/dashboard/shotter.ts')
const SHOT_FILE = /^[A-Za-z0-9._-]+\.png$/

const hex = (s: string | number[]) =>
  (typeof s === 'string' ? Buffer.from(s, 'utf8') : Buffer.from(s)).toString('hex')
const ok = (body: string) => ({ status: 200, body })
const PNG = hex([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3])
const ICO = hex([0, 0, 1, 0, 1, 0, 16, 16])
const GIF = hex('GIF89a......')
const JPG = hex([0xff, 0xd8, 0xff, 0xe0, 0, 0, 0, 0])
const WEBP = hex('RIFF\0\0\0\0WEBPVP8 ')
const SVG = hex('<svg xmlns="http://www.w3.org/2000/svg"/>')
const out: unknown[] = []
const shape = (r: { body: Buffer; contentType: string } | null) =>
  r === null ? null : { contentType: r.contentType, body: r.body.toString('hex') }

const page = (links: string) => ok(hex(`<!doctype html><html><head>${links}</head></html>`))
type Probe = { name: string; hostname: string; exposed: boolean; site?: boolean; table: Record<string, Entry> }
const probes: [string, Probe][] = [
  ['declared png', { name: 'a1', hostname: 'a1.example.org', exposed: true, table: {
    'http://app-a1:3000': page('<link rel="icon" href="/brand/mark.png">'),
    'http://app-a1:3000/brand/mark.png': ok(PNG),
    'http://app-a1:3000/icon.svg': ok(SVG) } }],
  ['declared order and filters', { name: 'a2', hostname: 'a2.example.org', exposed: true, table: {
    'http://app-a2:3000': page(`<LINK REL='Shortcut Icon' HREF='/s.ico'><link rel="stylesheet" href="/x.css"><link data-rel="iconic" href="/no.png"><link rel="icon" href="https://cdn.example.com/c.png"><link rel="apple-touch-icon" href="/t.png"><linked rel="icon" href="/n.png">`),
    'http://app-a2:3000/s.ico': { status: 404, body: '' },
    'http://app-a2:3000/t.png': ok(GIF),
    'http://app-a2:3000/icon.svg': ok(SVG) } }],
  ['data-rel names icon', { name: 'a2b', hostname: 'a2b.example.org', exposed: false, table: {
    'http://app-a2b:3000': page('<link data-rel="icon" href="/d.png">'),
    'http://app-a2b:3000/d.png': ok(JPG) } }],
  ['iconic is not icon', { name: 'a2c', hostname: 'a2c.example.org', exposed: false, table: {
    'http://app-a2c:3000': page('<link rel="iconic" href="/d.png"><link rel=icon href="/e.png">'),
    'http://app-a2c:3000/d.png': ok(JPG), 'http://app-a2c:3000/e.png': ok(JPG) } }],
  ['container down, public answers', { name: 'a3', hostname: 'custom.example.org', exposed: true, table: {
    'http://app-a3:3000': 'throw',
    'https://custom.example.org': { status: 500, body: '' },
    'https://custom.example.org/apple-icon.png': ok(PNG) } }],
  ['not exposed: container only', { name: 'a4', hostname: 'a4.example.org', exposed: false, table: {
    'https://a4.example.org/icon.svg': ok(SVG) } }],
  ['redirect is no icon', { name: 'a5', hostname: 'a5.example.org', exposed: true, table: {
    'http://app-a5:3000/icon.svg': { status: 302, body: hex('<html>login</html>') },
    'https://a5.example.org/favicon.ico': ok(ICO) } }],
  ['mislabelled text skipped', { name: 'a6', hostname: 'a6.example.org', exposed: false, table: {
    'http://app-a6:3000/icon.svg': ok(hex('data:image/png;base64,AAAA')),
    'http://app-a6:3000/favicon.svg': ok(hex('﻿ \n<?xml version="1.0"?>\n<SVG xmlns="x"/>')),
  } }],
  ['xml prolog without svg', { name: 'a7', hostname: 'a7.example.org', exposed: false, table: {
    'http://app-a7:3000/icon.svg': ok(hex('<?xml version="1.0"?><svgx/>')),
    'http://app-a7:3000/icon.png': ok(WEBP) } }],
  ['too large', { name: 'a8', hostname: 'a8.example.org', exposed: false, table: {
    'http://app-a8:3000/icon.svg': ok(hex('<svg>' + ' '.repeat(100_000) + '</svg>')),
    'http://app-a8:3000/favicon.ico': ok(ICO) } }],
  ['empty and cursor ico', { name: 'a9', hostname: 'a9.example.org', exposed: false, table: {
    'http://app-a9:3000/icon.svg': ok(''),
    'http://app-a9:3000/favicon.svg': ok(hex([0, 0, 2, 0, 1, 0, 0, 0])) } }],
  ['nothing answers', { name: 'a10', hostname: 'a10.example.org', exposed: true, table: {} }],
  ['site icon', { name: 'site-x', hostname: 'x.example.net', exposed: true, site: true, table: {
    'https://x.example.net': page('<link rel="icon" href="/fav.png">'),
    'https://x.example.net/fav.png': ok(PNG) } }],
  ['declared deduped', { name: 'a11', hostname: 'a11.example.org', exposed: false, table: {
    'http://app-a11:3000': page('<link rel="icon" href="/favicon.ico"><link rel="icon" href="/favicon.ico">'),
    'http://app-a11:3000/favicon.ico': ok(ICO) } }],
]
for (const [c, p] of probes) {
  table = p.table
  const r = p.site ? await icon.siteIcon(p.name, p.hostname) : await icon.appIcon(p.name, p.hostname, p.exposed)
  out.push({ op: 'probe', case: c, input: { args: p }, output: { value: shape(r) } })
}

const plans: [string, unknown, unknown][] = [
  ['matches', [
    { name: 'iris', remote: 'Owner/Iris' }, { name: 'site', remote: 'owner/portfolio' },
    { name: 'none', remote: null }, { name: '-bad', remote: 'owner/iris' }, { name: 'a/b', remote: 'owner/iris' },
    { name: 'other', remote: 'owner/other' }, { name: 'iris', remote: 'owner/hermes' },
  ], [
    { repo: 'owner/iris', key: 'app:iris' }, { repo: 'owner/hermes', key: 'app:hermes' },
    { repo: 'owner/portfolio', key: 'site:pf' }, { repo: 'OWNER/IRIS', key: 'app:iris2' },
  ]],
]
for (const [c, w, p] of plans)
  out.push({ op: 'plan', case: c, input: { args: { workspaces: w, projects: p } }, output: { value: [...ws.iconPlan(w as never, p as never)] } })

const dir = mkdtempSync(join(tmpdir(), 'icons-'))
const before: Record<string, string> = { 'iris.icon': PNG, 'gone.icon': PNG, 'old.icon.tmp': PNG, 'keep.txt': hex('x'), 'hermes.icon': SVG }
for (const [f, b] of Object.entries(before)) writeFileSync(join(dir, f), Buffer.from(b, 'hex'))
const want: [string, { body: string; contentType: string }][] = [
  ['iris', { body: PNG, contentType: 'image/png' }],
  ['hermes', { body: ICO, contentType: 'image/x-icon' }],
  ['new', { body: WEBP, contentType: 'image/webp' }],
  ['gif', { body: GIF, contentType: 'image/gif' }],
  ['..', { body: PNG, contentType: 'image/png' }],
  ['big', { body: hex('<svg>' + ' '.repeat(65_536) + '</svg>'), contentType: 'image/svg+xml' }],
]
const res = await ws.writeIcons(new Map(want.map(([n, i]) => [n, { body: Buffer.from(i.body, 'hex'), contentType: i.contentType }])), dir)
const after: Record<string, string> = {}
for (const f of readdirSync(dir).sort()) after[f] = readFileSync(join(dir, f)).toString('hex')
out.push({ op: 'write', case: 'converge', input: { args: { before, icons: want } }, output: { value: { written: res.written, removed: [...res.removed].sort(), after } } })
mkdirSync(join(dir, 'unused'), { recursive: true })

const names = ['iris', 'a', 'a-b', '-a', 'a-', 'A', 'a_b', 'x'.repeat(59), 'x'.repeat(60), '', '../x', 'a.b']
for (const n of names) out.push({ op: 'app_name', case: n, input: { args: n }, output: { value: isAppName(n) } })
const runs = ['20261201-120000-iris', '20261201-120000-a.b_c-d', '2026120-120000-x', '20261201-12000-x', '20261201-120000-', '20261201-120000-a/b', '20261201_120000-x', '20261201-120000-x\n']
for (const r of runs) out.push({ op: 'run_id', case: r, input: { args: r }, output: { value: RUN_ID.test(r) } })
const files = ['shot.png', 'a-1_b.c.png', '.png', 'x.PNG', 'x.png.txt', '../x.png', 'a b.png', 'x.png\n']
for (const f of files) out.push({ op: 'shot_file', case: f, input: { args: f }, output: { value: SHOT_FILE.test(f) } })

for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
