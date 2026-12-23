// What a browser shows when the server does not answer: this page, not its own.
//
// Nothing else is served from here. It keeps no file of the app and no answer,
// so it can never show an old version: every page is asked of the server first,
// and everything that is not a page (scripts, /operations, /api, streams)
// goes past it.

/** Not the app's pages: signing in, what programs call, a return from GitHub. */
const NOT_OURS = /^\/(?:access|api|operations|mcp|auth|settings\/github\/callback)(?:\/|$)/

const page = (title, doing) => `<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">
<meta http-equiv="refresh" content="5">
<title>Daedalus</title>
<style>
:root{background:light-dark(#fdfdfd,#1c1c1e);color:light-dark(#1c1c1e,#f2f2f4)}
body{margin:0;min-height:100dvh;display:grid;place-items:center;text-align:center;font:16px/1.5 system-ui,sans-serif}
main{max-width:26rem;padding:1.5rem}
h1{margin:0;font-size:1.25rem;font-weight:620}
p{margin:.25rem 0 0;opacity:.7}
</style></head>
<body><main role="status"><h1>${title}</h1><p>${doing}</p></main></body></html>`

const away = () =>
  new Response(
    navigator.onLine
      ? page('The server does not answer', 'It may be off or restarting. This page keeps trying.')
      : page('This device is offline', 'This page opens when there is a network.'),
    {
      status: 503,
      headers: {
        'content-type': 'text/html; charset=utf-8',
        'cache-control': 'no-store',
        'content-security-policy': "default-src 'none'; style-src 'unsafe-inline'",
      },
    },
  )

self.addEventListener('install', () => self.skipWaiting())
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()))
self.addEventListener('fetch', (event) => {
  const { request } = event
  if (request.mode !== 'navigate' || request.method !== 'GET') return
  if (NOT_OURS.test(new URL(request.url).pathname)) return
  event.respondWith(
    fetch(request).then((r) => (r.status >= 502 && r.status <= 504 ? away() : r), away),
  )
})
