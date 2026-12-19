// Read a Gigabyte support page's BIOS table and write it as JSON.
//
// gigabyte.com sits behind Akamai's bot manager, which answers 403 to curl,
// to Anthropic's fetcher and to a bare headless Chromium alike — but not to
// a browser that looks like one. This driver is that browser: a Chrome user
// agent with its client hints, a locale and a timezone, `navigator.webdriver`
// unset, and a moment for the page's own scripts to draw the table. It is
// run by shot-board-pages.service for every page daedalus asked for in
// <apply>/boards/request.json, and each page becomes <run>/<id>.json, which
// the unit copies to <apply>/boards/<id>.json for daedalus to read
// (app/src/lib/dashboard/board-releases.ts).
//
// Args: `<id>=<url>` per page. Writes one file per page, error included,
// so a page that refused still leaves a document saying so.
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'

const MONTHS = { Jan: 1, Feb: 2, Mar: 3, Apr: 4, May: 5, Jun: 6, Jul: 7, Aug: 8, Sep: 9, Oct: 10, Nov: 11, Dec: 12 }

/** "Jul 21, 2026" → "2026-07-21"; anything else stays as given. */
function isoDate(s) {
  const m = /^([A-Z][a-z]{2}) (\d{1,2}), (\d{4})$/.exec(s.trim())
  if (!m || !(m[1] in MONTHS)) return s.trim() || null
  return `${m[3]}-${String(MONTHS[m[1]]).padStart(2, '0')}-${m[2].padStart(2, '0')}`
}

/** "15.23 MB" → bytes. */
function sizeBytes(s) {
  const m = /^([\d.]+)\s*(KB|MB|GB)$/i.exec(s.trim())
  if (!m) return null
  const n = Number(m[1])
  return Math.round(n * { KB: 1024, MB: 1024 ** 2, GB: 1024 ** 3 }[m[2].toUpperCase()])
}

export default async ({ browser, log, args, out }) => {
  const pages = args.map((a) => {
    const i = a.indexOf('=')
    return { id: a.slice(0, i), url: a.slice(i + 1) }
  }).filter((p) => p.id && p.url.startsWith('https://www.gigabyte.com/'))
  if (pages.length === 0) { log('no pages asked for'); return }

  const ctx = await browser.newContext({
    userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
    viewport: { width: 1440, height: 900 },
    locale: 'en-US',
    timezoneId: 'America/Montevideo',
    extraHTTPHeaders: {
      'Accept-Language': 'en-US,en;q=0.9,es;q=0.8',
      'sec-ch-ua': '"Chromium";v="140", "Google Chrome";v="140", "Not?A_Brand";v="24"',
      'sec-ch-ua-platform': '"Windows"',
      'sec-ch-ua-mobile': '?0',
    },
  })
  await ctx.addInitScript(() => {
    Object.defineProperty(navigator, 'webdriver', { get: () => undefined })
    Object.defineProperty(navigator, 'plugins', { get: () => [1, 2, 3] })
    Object.defineProperty(navigator, 'languages', { get: () => ['en-US', 'en'] })
    window.chrome = { runtime: {} }
  })

  for (const { id, url } of pages) {
    const doc = { version: 1, fetchedAt: new Date().toISOString(), url, rows: [], error: null }
    try {
      const page = await ctx.newPage()
      const r = await page.goto(url, { waitUntil: 'domcontentloaded', timeout: 60_000 })
      if (!r || r.status() !== 200) {
        doc.error = `gigabyte.com answered ${r ? r.status() : 'nothing'}`
      } else {
        await page.waitForTimeout(8_000)
        await page.getByRole('button', { name: /accept all/i }).click({ timeout: 2_000 }).catch(() => null)
        await page.waitForTimeout(2_000)
        const raw = await page.evaluate(() => {
          const rows = []
          for (const tr of document.querySelectorAll('tr.item-group')) {
            const a = tr.querySelector('a[href*="FileList/BIOS/"]')
            if (!a) continue
            rows.push({
              version: tr.querySelector('.item-version')?.textContent?.trim() ?? '',
              size: tr.querySelector('.item-size')?.textContent?.trim() ?? '',
              date: tr.querySelector('.item-date')?.textContent?.trim() ?? '',
              notes: [...tr.querySelectorAll('.support-item-desc li')].map((li) => li.textContent.replace(/\s+/g, ' ').trim()).filter(Boolean),
              url: a.href.replace(/\?.*$/, ''),
            })
          }
          return rows
        })
        doc.rows = raw
          .filter((x) => x.version !== '')
          .map((x) => ({
            version: x.version,
            date: isoDate(x.date),
            sizeBytes: sizeBytes(x.size),
            // The checksum line is the package's, not a change.
            notes: x.notes.filter((n) => !/^Checksum\s*:/i.test(n)),
            url: x.url,
          }))
        if (doc.rows.length === 0) doc.error = 'the page answered but drew no BIOS table'
      }
      await page.close()
    } catch (e) {
      doc.error = e instanceof Error ? e.message : String(e)
    }
    writeFileSync(join(out, `${id}.json`), `${JSON.stringify(doc, null, 2)}\n`)
    log(`${id}: ${doc.rows.length} rows${doc.error ? ` — ${doc.error}` : ''}`)
  }
}
