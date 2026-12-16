// Run with Playwright and Chromium. The test intercepts every request.
import assert from 'node:assert/strict'
import { join } from 'node:path'
import { chromium } from 'playwright'

const dist = process.argv[2]
const browser = await chromium.launch()
try {
  const page = await browser.newPage()
  page.setDefaultTimeout(10000)
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  const theme = { presetId: 'terracotta', scheme: 'dark' }
  const site = {
    baseDomain: 'example.invalid',
    owner: 'example',
    registryHost: 'registry.example.invalid',
    grafanaUrl: 'https://grafana.example.invalid',
  }
  const answers = {
    'shell.shell': { theme, site, engineOverride: false, modules: [] },
    'shell.login_shell': { theme, site },
    'identity.session': { provider: null, local: null, signedIn: false },
    'profile.account': null,
    'apps.list': { apps: [], external: [], offboxStatus: [], applyStatus: null },
    'site.site_edit': { changes: [], moduleChanges: [] },
    'nodes.nodes_change': [],
    'profile.operator': { user: 'tester', group: 'users' },
    'profile.profile': { ok: false, reason: 'Profile unavailable' },
    'shell.palette': { apps: [], machines: [] },
    'shell.rail_badges': {},
    'settings.save_theme': theme,
  }
  const writes = []
  let state = 'ready'
  await page.route('**/*', async (route) => {
    const req = route.request()
    const url = new URL(req.url())
    const path = url.pathname
    if (url.origin !== 'https://controller.invalid') return route.abort()
    if (path === '/operations/bootstrap') {
      if (state === 'down') return route.abort()
      if (state === 'stale') return route.fulfill({ json: { version: 2 } })
      if (state === 'expired') return route.fulfill({ status: 401 })
      return route.fulfill({
        json: { version: 1, revision: 'test', allowed: Object.keys(answers) },
      })
    }
    if (state === 'offline-shell' && path === '/operations/shell.shell') return route.abort()
    if (path.startsWith('/operations/')) {
      const { requestId, id, input } = req.postDataJSON()
      assert.equal(req.method(), 'POST')
      assert.equal('/operations/' + id, path)
      assert.ok(Object.hasOwn(answers, id))
      if (id === 'settings.save_theme') {
        writes.push(input.scheme)
        theme.scheme = input.scheme
      }
      return route.fulfill({ json: { version: 1, requestId, value: answers[id] } })
    }
    if (path.startsWith('/assets/') || path === '/icon.svg' || path === '/icon.png')
      return route.fulfill({ path: join(dist, path) })
    if (['/', '/apps', '/login', '/profile'].includes(path))
      return route.fulfill({ path: join(dist, 'index.html') })
    return route.fulfill({ status: 404 })
  })
  await page.goto('https://controller.invalid/login?signedOut=1')
  await page.getByRole('heading', { name: 'Sign in' }).waitFor()
  await page.locator('img[src="/icon.svg"]').evaluate((img) => img.decode())
  assert.equal(
    await page.locator('img[src="/icon.svg"]').evaluate((img) => img.naturalWidth > 0),
    true,
  )
  await page.goto('https://controller.invalid/')
  await page.getByRole('heading', { name: 'Apps', exact: true }).first().waitFor()
  await page.goto('https://controller.invalid/profile')
  await page.getByText('tester', { exact: true }).first().waitFor()
  for (const scheme of ['light', 'dark']) {
    await page.keyboard.press('Control+k')
    await page.getByText('Use the ' + scheme + ' theme', { exact: true }).click()
    await page.waitForFunction((s) => document.documentElement.dataset.theme === s, scheme)
  }
  assert.deepEqual(writes, ['light', 'dark'])
  await page.setViewportSize({ width: 375, height: 812 })
  await page.reload()
  await page.getByRole('heading', { name: 'Profile', exact: true }).waitFor()
  for (const [mode, message] of [
    ['offline-shell', 'unavailable'],
    ['down', 'unavailable'],
    ['stale', 'Reload before'],
    ['expired', 'Sign in to continue'],
  ]) {
    state = mode
    await page.reload()
    await page.getByText(message, { exact: false }).first().waitFor()
  }
  assert.deepEqual(errors, [])
  console.log('Login, icon, profile, theme round trip, mobile reload and startup failures passed')
} finally {
  await browser.close()
}
