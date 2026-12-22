// Exercise the production SSR middleware without credentials, a database or a listener.
import assert from 'node:assert/strict'

process.env.DATABASE_URL = 'postgres://unused:unused@127.0.0.1/db'
process.env.PROXY_PROOF = 'fixture'
const { default: app, controllerFetch } = await import('../dist/server/server.js')
const call = async (
  id,
  fn = controllerFetch,
  proof = 'fixture',
  origin = 'https://controller.invalid',
  input = undefined,
) => {
  const url = 'https://controller.invalid/api/controller/' + id
  const res = await fn(
    new Request(url, {
      headers: {
        'x-proxy-proof': proof,
        'x-controller-revision': 'one',
        'x-controller-required': id === 'shell.login_shell' ? 'signin' : 'owner',
        origin,
        'content-type': 'application/json',
      },
      ...(id === 'bootstrap'
        ? {}
        : {
            method: 'POST',
            body: JSON.stringify({ version: 1, revision: 'one', requestId: 'a', id, input }),
          }),
    }),
  )
  const data = await res.json().catch(() => null)
  return [res.status, data]
}
const [status, data] = await call('bootstrap')
assert.equal(status, 200)
// Signed out, the sign-in page's shell alone (the identity.* four retired in 6.4.5).
assert.deepEqual(data.allowed, ['shell.login_shell'])
assert.equal((await call('bootstrap', app.fetch))[0], 401)
assert.equal((await call('bootstrap', controllerFetch, ''))[0], 403)
assert.equal((await call('apps.list'))[0], 401)
assert.equal((await call('apply'))[0], 401)
assert.equal(
  (await call('shell.login_shell', controllerFetch, 'fixture', 'https://outside.invalid'))[0],
  403,
)
// A retired id is refused to a stranger like any other operation.
assert.equal((await call('identity.session'))[0], 401)

process.env.READER_TOKEN = 'test-reader'
for (const [id, status] of [
  ['bootstrap', 200],
  ['shell.login_shell', 200],
  ['apply', 403],
  ['identity.session', 403],
  ['apps.variable_reveal', 403],
]) {
  const read = Buffer.from(
    JSON.stringify({ id, version: 1, revision: 'one', requestId: 'r' }),
  ).toString('base64')
  const response = await controllerFetch(
    new Request('https://controller.invalid/api/controller/' + id, {
      headers: {
        'x-reader-token': 'test-reader',
        'x-controller-revision': 'one',
        'x-controller-read': read,
      },
    }),
  )
  assert.equal(response.status, status, id)
}

// A controller deployment must not serve the old UI on either transport.
process.env.CONTROLLER_API_ONLY = '1'
for (const fetcher of [app.fetch.bind(app), controllerFetch]) {
  for (const path of ['/', '/apps', '/access', '/_serverFn/test', '/assets/test.js']) {
    const response = await fetcher(new Request(`https://controller.invalid${path}`))
    assert.equal(response.status, 404, path)
  }
}
assert.equal((await call('bootstrap', app.fetch.bind(app)))[0], 404)
assert.equal((await call('bootstrap'))[0], 200)
assert.equal((await call('apply'))[0], 401)
