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
    'modules.tabs': { categories: {} },
    'profile.account': null,
    'apps.list': { apps: [], external: [], offboxStatus: [], applyStatus: null },
    'profile.operator': { user: 'tester', group: 'users' },
    'profile.profile': { ok: false, reason: 'Profile unavailable' },
    'shell.palette': { apps: [], machines: [], logs: [] },
    'modules.module_switches': [],
    'machines.machine_nodes': [],
    'runs.verdict': {
      checkedAt: 0,
      home: { status: 'fine', says: 'Everything is fine.', since: null, concerns: [], muted: [], unread: [] },
      services: [],
      computers: [],
    },
    'runs.now': { checkedAt: 0, now: [] },
    'runs.waiting': { checkedAt: 0, things: [], unread: [] },
    'runs.activity': { checkedAt: 0, events: [], next: null, unread: [] },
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
    if (['/', '/profile', '/access/sign-in'].includes(path))
      return route.fulfill({ path: join(dist, 'index.html') })
    return route.fulfill({ status: 404 })
  })
  // The legacy /login page went in 6.4.5: the controller's own sign-in
  // (/access) is the only one, and the controller redirects /login there.
  await page.goto('https://controller.invalid/')
  await page.getByRole('heading', { name: 'Home', exact: true }).first().waitFor()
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
  await page.getByRole('heading', { name: 'You', exact: true }).waitFor()
  for (const [mode, message] of [
    ['offline-shell', 'The server did not answer this'],
    ['down', 'The server does not answer'],
    ['stale', 'Daedalus was updated'],
  ]) {
    state = mode
    await page.reload()
    await page.getByText(message, { exact: false }).first().waitFor()
  }
  // Signed out: the controller's own sign-in page takes over.
  state = 'expired'
  await page.reload()
  await page.waitForURL('**/access/sign-in')
  assert.deepEqual(errors, [])
  console.log('Login, icon, profile, theme round trip, mobile reload and startup failures passed')
} finally {
  await browser.close()
}
