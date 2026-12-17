// Records lib/build-detect.ts `detectionFromStatus` on synthetic `detected`
// values, into detect.json: [{op, case, input: {args}, output: {value}}].
// Each value is handed to Node as Postgres jsonb would hand it back, every
// object's keys shortest first then bytewise, since the page reads the row
// from that column. Pure: nothing is faked. The Rust replay is
// deploy/tests/detect.rs.
const d = await import('/w/app/src/lib/build-detect.ts')

const jsonb = (v: unknown): unknown => {
  if (Array.isArray(v)) return v.map(jsonb)
  if (v === null || typeof v !== 'object') return v
  const keys = Object.keys(v).sort((a, b) => {
    const [x, y] = [Buffer.from(a), Buffer.from(b)]
    return x.length - y.length || Buffer.compare(x, y)
  })
  return Object.fromEntries(keys.map((k) => [k, jsonb((v as Record<string, unknown>)[k])]))
}

const info = {
  success: true,
  railpackVersion: '0.9.2',
  detectedProviders: ['node', 'staticfile', '', 3],
  metadata: { nodeRuntime: 'tanstack-start', nodeIsSPA: 'false' },
  resolvedPackages: {
    zx: { requestedVersion: '8', resolvedVersion: '8.1.0', source: 'package.json' },
    pnpm: { requestedVersion: '10.12.1', resolvedVersion: '10.12.1+sha512.abc', source: '.tool-versions' },
    node: { requestedVersion: '24', resolvedVersion: '24.4.0', source: 'mise.toml' },
    python: { requestedVersion: '3.13' },
    bun: { resolvedVersion: '' },
    caddy: 'not an object',
    ab: { resolvedVersion: '1' },
  },
  logs: [
    { Level: 'warn', Msg: 'config file format is not yet finalized', DocsPath: '/config' },
    { level: 'Suggestion', msg: 'set token=ghp_0123456789abcdef0123456789abcdef0123 somewhere' },
    { message: 'plain' },
    { Msg: '' },
    'not a record',
  ],
}
const plan = {
  deploy: { startCommand: 'node start.mjs' },
  secrets: { ZED: '', API_KEY: '', DB: '' },
  steps: [
    { name: 'packages:apt:runtime', commands: [
      { customName: 'install apt packages: chromium  libnss3 chromium' },
      { cmd: "sh -c 'apt-get update && apt-get install -y curl git && rm -rf /x'" },
      { cmd: 'apt-get install -y ;apt-get install -y   tini' },
      'not a record',
    ] },
    { name: 'packages:apt:build', commands: [{ customName: 'install apt packages: gcc' }] },
  ],
}
const cases: [string, unknown][] = [
  ['full', { info, plan }],
  ['secrets as a list', { info: { success: false }, plan: { secrets: ['A', '', 7, 'B'], deploy: 'x' } }],
  ['spa as a boolean', { info: { metadata: { nodeIsSPA: true } } }],
  ['no info keys', { info: { other: 1 }, plan }],
  ['info not a record', { info: [1], plan }],
  ['not a record', 'x'],
  ['null', null],
  ['no plan', { info: { logs: [{ Msg: 'only' }], resolvedPackages: [] } }],
  ['resolved only requested', { info: { resolvedPackages: { node: { requestedVersion: '22' } } } }],
]
const out: unknown[] = []
for (const [c, v] of cases) {
  const shaped = jsonb(v)
  out.push({ op: 'detection', case: c, input: { args: shaped }, output: { value: d.detectionFromStatus(shaped) } })
}
for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
