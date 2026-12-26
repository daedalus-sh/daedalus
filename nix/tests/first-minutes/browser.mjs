// What a person does in their browser in the first ten minutes, by a program:
// `browser <step> [argument…]`. Each call is a window opened and closed again,
// with the same profile, so a test may stop between any two steps. Chromium's own
// stand-in for a fingerprint reader holds the passkeys; they are kept in the
// profile's folder in between.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT)
const [step, ...args] = process.argv.slice(2)
const at = process.env.PROFILE ?? `${process.env.HOME}/browser`
const kept = `${at}/passkeys.json`
const HOME = process.env.HOME_PAGE ?? 'http://daedalus.localhost'
// A server shows its usual first page once an app runs, and keeps this one beside it.
const START = HOME.startsWith('https:') ? `${HOME}/start` : HOME
const within = Number(process.env.WITHIN ?? 60) * 1000

mkdirSync(at, { recursive: true })
const context = await chromium.launchPersistentContext(at, {
  executablePath: process.env.CHROMIUM,
  // A server without a domain has a certificate that nobody knows.
  ignoreHTTPSErrors: HOME.startsWith('https:'),
  viewport: { width: 1280, height: 900 },
  proxy: process.env.PROXY ? JSON.parse(process.env.PROXY) : undefined,
})
context.setDefaultTimeout(within)

/** A page whose fingerprint reader always says yes. */
async function open(url) {
  const page = await context.newPage()
  const cdp = await context.newCDPSession(page)
  await cdp.send('WebAuthn.enable')
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      transport: 'internal',
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  })
  if (existsSync(kept))
    for (const credential of JSON.parse(readFileSync(kept, 'utf8')))
      await cdp.send('WebAuthn.addCredential', { authenticatorId, credential })
  page.keep = async () => {
    const { credentials } = await cdp.send('WebAuthn.getCredentials', { authenticatorId })
    writeFileSync(kept, JSON.stringify(credentials), { flush: true })
  }
  await page.goto(url, { timeout: within })
  return page
}
const row = (page, app) => page.locator(`[data-app="${app}"]`)

const STEPS = {
  /** Becomes the owner, at the address the home gave. */
  async owner(url, name, password) {
    const page = await open(url)
    await page.getByLabel('Your name').fill(name)
    if (password) {
      const other = page.getByRole('button', { name: 'Use a password instead' })
      if (await other.count()) await other.click()
      await page.getByLabel('Password').fill(password)
      await page.getByRole('button', { name: 'Continue', exact: true }).click()
    } else {
      await page.getByRole('button', { name: 'Continue with a passkey' }).click()
    }
    await page.waitForURL('**/start')
    await page.getByText('Pick your first app').waitFor()
    await page.keep()
  },
  /** Signs in again with the passkey made before. */
  async back() {
    const page = await open(`${HOME}/access/sign-in`)
    await page.getByRole('button', { name: /passkey/ }).click()
    await page.waitForURL('**/start')
    await page.keep()
  },
  async pick(app) {
    const page = await open(START)
    await row(page, app).getByRole('button', { name: 'Get' }).click()
    await page.locator(`[data-app="${app}"]:not([data-stands="offered"])`).waitFor()
  },
  /** Waits until it runs, where it does not open. */
  async runs(app) {
    const page = await open(START)
    await page.locator(`[data-app="${app}"][data-stands="runs"]`).waitFor()
  },
  /** From a server's usual first page back to the one it began on. */
  async around() {
    const page = await open(HOME)
    await page.getByRole('link', { name: 'First apps and your phone' }).click()
    await page.waitForURL('**/start')
    await page.getByText('On your phone', { exact: true }).waitFor()
  },
  /** The first page has the app, once its Apply has ended. */
  async listed(name) {
    const page = await open(HOME)
    for (const until = Date.now() + 90_000; ; await page.reload()) {
      const tile = page.getByRole('link', { name })
      if (await tile.first().waitFor({ timeout: 5000 }).then(() => true, () => false))
        return await tile.first().getAttribute('href')
      if (Date.now() > until) throw new Error(`${name} is not on the first page`)
    }
  },
  /** Waits for Open, presses it, and says what the app shows. */
  async open(app) {
    const page = await open(START)
    const link = row(page, app).getByRole('link', { name: 'Open' })
    await link.waitFor()
    const [shown] = await Promise.all([context.waitForEvent('page'), link.click()])
    await shown.waitForLoadState('load')
    const answer = await shown.evaluate(() => fetch(location.href).then((r) => r.status))
    if (answer !== 200) throw new Error(`${shown.url()} answers ${answer}`)
    return { url: shown.url(), title: await shown.title() }
  },
  /** One look: how each app stands, and what is said beside it. */
  async look() {
    const page = await open(START)
    await page.waitForLoadState('networkidle')
    const apps = page.locator('[data-app]')
    const said = await apps.evaluateAll((all) =>
      all.map((e) => [e.dataset.app, { stands: e.dataset.stands, says: e.innerText }]),
    )
    return {
      path: new URL(page.url()).pathname,
      onlyHere: await page.locator('[data-only-here]').count(),
      apps: Object.fromEntries(said),
      title: await page.locator('h1').first().innerText(),
    }
  },
  /** Shows a code, writes what its picture holds to a file, and says yes to who comes. */
  async phone(file, password) {
    const page = await open(START)
    await page.getByRole('button', { name: /Show a (new )?code/ }).click()
    // Asked for until it is there: the page says "Making a code" first.
    const link = () =>
      page.evaluate(async () => (await (await fetch('/access/api/meeting')).json()).now?.link)
    let shown
    while (!(shown = await link())) await page.waitForTimeout(200)
    writeFileSync(file, shown)
    // An owner without a passkey says it with the password.
    if (password) await page.getByLabel('Your password').fill(password)
    await page.getByRole('button', { name: 'It is mine' }).click()
    await page.getByText(/has joined|may join/).waitFor()
    await page.keep()
  },
  /** Says yes to whoever came by a code shown elsewhere. */
  async mine() {
    const page = await open(START)
    await page.getByRole('button', { name: 'It is mine' }).click()
    await page.getByText(/has joined|may join/).waitFor()
    await page.keep()
  },
  /** Allows the models of this computer, or not. */
  async switch(on) {
    const page = await open(START)
    await page.locator('[data-models-at="here"] [role="switch"]').click()
    await page.locator(`[data-models-at="here"][data-allows="${on === 'on'}"]`).waitFor()
  },
  /** A new chat: asks, and gives what the chat says once `until` is in it, or shows it unasked. The
   * first words of an answer are written to `first` as they come. */
  async chat(question, until, picture, first) {
    const page = await open(HOME.replace(/\/\/[^.]+/, '//chat'))
    const field = page.locator('#chat-input')
    await field.waitFor()
    // What is new in this version, said once.
    const news = page.getByRole('button', { name: /Okay, Let.s Go/ })
    const shown = news.waitFor({ timeout: 3000 })
    if (await shown.then(() => true, () => false)) await news.click()
    if (!question) return await page.screenshot({ path: picture }).then(() => 'done')
    await field.click()
    await page.keyboard.type(question)
    await page.keyboard.press('Enter')
    if (first) {
      await page.getByText('word2').waitFor()
      writeFileSync(first, 'word2')
    }
    const seen = page.locator('#messages-container').getByText(new RegExp(until)).last()
    await seen.waitFor()
    if (picture) await page.screenshot({ path: picture })
    return { answer: await seen.innerText() }
  },
  /** What a page of another site gets when it asks these addresses from this browser. */
  async other(url, ...asked) {
    const page = await open(url)
    return await page.evaluate(async (all) => {
      const got = {}
      const messages = [{ role: 'user', content: 'stolen' }]
      const body = JSON.stringify({ model: 'meadow-4b', messages })
      const headers = { 'content-type': 'application/json' }
      for (const to of all)
        for (const [how, more] of [
          ['read', {}],
          ['send', { method: 'POST', body, mode: 'no-cors' }],
          ['ask', { method: 'POST', body, headers }],
        ])
          got[`${how} ${to}`] = await fetch(to, { credentials: 'include', ...more }).then(
            (r) => `${r.type} ${r.status}`,
            (e) => String(e),
          )
      return got
    }, asked)
  },
  /** Any page, as a picture and its words. */
  async see(url, file) {
    const page = await open(url)
    await page.waitForLoadState('networkidle')
    if (file) await page.screenshot({ path: file, fullPage: true })
    return { url: page.url(), text: await page.locator('body').innerText() }
  },
  /** The same page in every size and light. */
  async pictures(name, url) {
    const page = await open(url || START)
    for (const [size, width, height] of [
      ['wide', 1280, 900],
      ['narrow', 390, 844],
    ])
      for (const colorScheme of ['light', 'dark']) {
        await page.setViewportSize({ width, height })
        await page.emulateMedia({ colorScheme })
        await page.waitForTimeout(400)
        await page.screenshot({ path: `${name}-${size}-${colorScheme}.png`, fullPage: true })
      }
  },
}

try {
  const said = await STEPS[step](...args)
  console.log(JSON.stringify(said ?? 'done'))
} catch (e) {
  const page = context.pages().at(-1)
  console.error(String(e).slice(0, 2000))
  console.error(page?.url(), (await page?.locator('body').innerText().catch(() => '')) ?? '')
  process.exitCode = 1
}
await context.close()
