#!/usr/bin/env bash
# Writes targets.json: what Node's real `loadMetrics` (app/src/modules/
# monitoring/data/metrics.ts) makes of each recorded `/api/v1/targets`
# reply: the three fields it fills (targetsUp, targetsDown, down). The
# replies are synthetic, no network; `getJson` and the release gap are
# stubbed, every Prometheus read answers empty. The Rust parity test
# (daily/targets.rs) projects the same bodies through the reader and the
# controller. Run after `app/node_modules` is installed (or name another
# with NODE_MODULES, mounted as an overlay); commit the result with any
# change to either side.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC docker.io/library/node:24 \
  bash -ec 'cat >/tmp/targets.cjs; node_modules/.bin/tsx /tmp/targets.cjs' >"$here/targets.json" <<'JS'
const assert = require('node:assert/strict')
let body
function stub(path, exports) {
  const filename = require.resolve(path)
  require.cache[filename] = { filename, loaded: true, exports }
}
stub('/w/app/src/lib/http.ts', {
  async getJson(url) {
    if (url === 'http://prometheus.invalid/api/v1/targets?state=any') return body
    assert.equal(url, 'http://prometheus.invalid/api/v1/status/buildinfo')
    return null
  },
})
stub('/w/app/src/modules/monitoring/data/gap.ts', { async monitoringGap() { return 'gap' } })
const { loadMetrics } = require('/w/app/src/modules/monitoring/data/metrics.ts')
const ctx = {
  prom: {
    controllerMetric: undefined,
    url: () => 'http://prometheus.invalid',
    scalars: async (q) => Object.fromEntries(Object.keys(q).map((k) => [k, null])),
    series: async () => [],
    bars: async () => [],
    scalar: async () => null,
  },
}
const t = (health, rest = {}) => ({ health, scrapeUrl: 'http://private.invalid/metrics', ...rest })
const cases = {
  unavailable: null,
  'no-data': { status: 'error', errorType: 'unavailable' },
  'no-active': { status: 'success', data: { droppedTargets: [] } },
  empty: { status: 'success', data: { activeTargets: [] } },
  'all-up': { data: { activeTargets: [t('up', { labels: { job: 'a', instance: 'x:1' } }), t('up')] } },
  mixed: {
    data: {
      activeTargets: [
        t('up', { labels: { job: 'node', instance: 'host:9100' } }),
        t('down', { labels: { job: 'immich', instance: 'immich:8081' }, lastError: 'server returned HTTP status 401 Unauthorized' }),
        t('unknown', { labels: { job: 'gatus', instance: 'gatus:8080' }, lastError: '' }),
        t('down', { scrapePool: 'pool-only' }),
        t('down', { labels: { job: null, instance: null }, scrapePool: 'from-pool', lastError: null }),
        t('down', { labels: {} }),
        t(undefined, { labels: { job: 'no-health', instance: 'i' } }),
        t('down', { labels: { job: 7, instance: 'numeric-job' }, lastError: 'context deadline exceeded — “ünïcödé” \u0007' }),
      ],
      droppedTargets: [{ discoveredLabels: { __address__: 'dropped.invalid' } }],
    },
  },
  'credential-in-error': {
    data: { activeTargets: [t('down', { labels: { job: 'x', instance: 'y' }, lastError: 'Get "http://scraper:hunter2hunter2hunter2@x.invalid/metrics": EOF' })] },
  },
  many: {
    data: { activeTargets: Array.from({ length: 300 }, (_, i) => t(i % 3 ? 'up' : 'down', { labels: { job: 'j' + (i % 7), instance: 'i' + i }, lastError: 'e' + i })) },
  },
}
async function run() {
  const out = []
  for (const [name, reply] of Object.entries(cases)) {
    body = reply === null ? null : JSON.parse(JSON.stringify(reply))
    const data = await loadMetrics(ctx)
    assert.equal(data.targetsState, undefined)
    const expected = { targetsUp: data.targetsUp, targetsDown: data.targetsDown, down: data.down }
    out.push({ name, body, expected })
  }
  process.stdout.write(JSON.stringify(out, null, 1) + '\n')
}
run().catch((e) => { console.error(e); process.exit(1) })
JS
echo "wrote $here/targets.json"
