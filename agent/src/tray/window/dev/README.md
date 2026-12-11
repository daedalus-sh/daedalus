# The window's page, in a browser

`preview.html` loads the page's own `../assets/app.css` and `app.js` with a
stand-in `window.ipc` (each ask goes to the console and to `window.__asks`)
and `mock.js`, which calls `window.agent.update(payload)` once a second with
moving data: counters that grow, a League game in progress, a runner job
running, log lines arriving. Nothing here ships; the binary serves
`assets/` alone.

Query string:

| Parameter | Values |
|---|---|
| `state` | `connected` (default), `disconnected`, `pending`, `unpaired`, `service-down` |
| `platform` | `macos` (default), `windows` |
| `theme` | `system` (default), `light`, `dark`: the saved preference |
| `section` | any section id, opened at start |
| `quiet` | present: no game, no runner job, no Claude, no provider |

## With shot

shot's browser reads `~/selfhost/shotter` as `/lab`, so copy the two
directories there and open the file:

```sh
mkdir -p ~/selfhost/shotter/assets/agent-window
cp -r agent/src/tray/window/{assets,dev} ~/selfhost/shotter/assets/agent-window/
shot quick 'file:///lab/assets/agent-window/dev/preview.html?platform=windows' \
  agent-window -- --viewport 1100x720 --settle 8000
```

Give it a few seconds to settle: the charts need readings to draw. To shoot
every section, or another size or colour scheme, use a driver:

```js
export default async ({ page, snap, sleep }) => {
  await page.setViewportSize({ width: 860, height: 560 })
  await page.emulateMedia({ colorScheme: 'light' })
  await page.goto('file:///lab/assets/agent-window/dev/preview.html?state=unpaired')
  await sleep(8000)
  for (const s of ['overview', 'network', 'activity', 'claude', 'runners',
                   'gaming', 'providers', 'machine', 'settings']) {
    await page.evaluate((x) => window.agent.navigate(x), s)
    await sleep(1200)
    await snap(s)
  }
}
```

Read `events.json` before the pictures: a page error there means the
screenshot is of a page that stopped updating.
