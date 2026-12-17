#!/usr/bin/env bash
# Writes labels.json: what Node's real loaders make of each recorded
# Prometheus answer for a version-label series — `loadPostgres`'s `version`
# (pg_static) and `loadGarage`'s `version` (garage_build_info), through the
# real `promVector` (`host/prom.ts`). The answers are synthetic, no network;
# `getJson` answers them, every other read is stubbed. The Rust parity test
# (daily/inputs.rs) projects the same bodies through the reader's
# projection (`daedalus_queries::labels`) and the controller. Run after
# `app/node_modules` is installed (or name another with NODE_MODULES,
# mounted as an overlay); commit the result with any change to either side.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC docker.io/library/node:24 \
  bash -ec 'cat >/tmp/labels.cjs; node_modules/.bin/tsx /tmp/labels.cjs' >"$here/labels.json" <<'JS'
const assert = require('node:assert/strict')
const bodies = {}
function stub(path, exports) {
  const filename = require.resolve(path)
  require.cache[filename] = { filename, loaded: true, exports }
}
stub('/w/app/src/lib/http.ts', {
  async getJson(url) {
    const query = decodeURIComponent(url.split('?query=')[1])
    return Object.hasOwn(bodies, query) ? bodies[query] : null
  },
})
stub('/w/app/src/host/env.ts', { env: { get: () => 'http://prometheus.invalid' } })
stub('/w/app/src/lib/dashboard/postgres.ts', { async postgresGap() { return 'gap' } })
stub('/w/app/src/lib/dashboard/github.ts', { EMPTY_GAP: 'empty', async versionGap() { return 'gap' } })
stub('/w/app/src/lib/dashboard/images.ts', {
  async imageTag() { return null },
  async imageVersion() { return { version: null } },
})
const { promVector } = require('/w/app/src/host/prom.ts')
const { loadPostgres } = require('/w/app/src/modules/database/data/postgres.ts')
const { loadGarage } = require('/w/app/src/modules/database/data/garage.ts')
const ctx = {
  hosts: { base: (h) => 'https://' + h + '.invalid' },
  prom: {
    controllerMetric: undefined,
    vector: promVector,
    scalars: async (q) => Object.fromEntries(Object.keys(q).map((k) => [k, null])),
    scalar: async () => null,
  },
}
const row = (metric) => ({ metric, value: [1, '1'] })
const ok = (...rows) => ({ status: 'success', data: { resultType: 'vector', result: rows } })
const series = {
  pg_static: {
    load: loadPostgres,
    cases: {
      unavailable: null,
      error: { status: 'error', errorType: 'bad_data' },
      'no-result': { status: 'success', data: {} },
      empty: ok(),
      short: ok(row({ __name__: 'pg_static', short_version: '17.2.0', version: 'PostgreSQL 17.2 on x86_64-pc-linux-musl', server: 'pg:5432' })),
      long: ok(row({ version: 'PostgreSQL 16.6 (Debian 16.6-1.pgdg120+1) on x86_64' })),
      'one-word': ok(row({ version: 'PostgreSQL' })),
      'first-of-two': ok(row({ version: 'PostgreSQL 17.1 x' }), row({ short_version: '17.2.0' })),
      'no-labels': ok(row({ __name__: 'pg_static' })),
      'no-status': { data: { result: [row({ short_version: '18.0.0' })] } },
    },
  },
  'garage_build_info{job="garage"}': {
    load: loadGarage,
    cases: {
      unavailable: null,
      empty: ok(),
      tagged: ok(row({ job: 'garage', version: 'v2.1.0', rustversion: '1.86' })),
      bare: ok(row({ version: '1.0.1' })),
      'v-only-once': ok(row({ version: 'vv1' })),
      'no-version': ok(row({ job: 'garage' })),
    },
  },
}
async function run() {
  const out = []
  for (const [query, { load, cases }] of Object.entries(series)) {
    for (const [name, reply] of Object.entries(cases)) {
      for (const k of Object.keys(bodies)) delete bodies[k]
      bodies[query] = reply === null ? null : JSON.parse(JSON.stringify(reply))
      const data = await load(ctx)
      out.push({ query, name, body: reply, expected: { version: data.version } })
    }
  }
  process.stdout.write(JSON.stringify(out, null, 1) + '\n')
}
run().catch((e) => { console.error(e); process.exit(1) })
JS
echo "wrote $here/labels.json"
