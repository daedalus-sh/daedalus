import assert from 'node:assert/strict'
import { test } from 'node:test'
import { bind, bootstrap } from './client.ts'
import operations from './operations.json' with { type: 'json' }

const read = bind('settings.theme', 'R')
const save = bind('settings.save_theme', 'W')
const session = {
  version: 1,
  revision: 'fixture',
  allowed: ['settings.theme', 'settings.save_theme'],
}

async function begin(t, respond, config = session) {
  const requests = []
  t.mock.method(globalThis, 'fetch', async (url, init) => {
    for (const option of ['mode', 'credentials']) assert.equal(init[option], 'same-origin')
    assert.equal(init.redirect, 'error')
    if (url === '/operations/bootstrap') return Response.json(config)
    const body = JSON.parse(init.body)
    requests.push(body)
    assert.equal(url, '/operations/' + body.id)
    assert.equal(init.method, 'POST')
    assert.equal(body.revision, config.revision)
    assert.ok(body.requestId)
    return respond(body, init.signal)
  })
  await bootstrap()
  return requests
}
test('access, mode and operation name are independent', () => {
  const exports = new Set()
  for (const [id, [file, name, builder, mode]] of Object.entries(operations)) {
    const key = file + '/' + name
    assert.ok(!exports.has(key))
    exports.add(key)
    assert.equal(mode, builder === 'readFn' || id === 'apps.variable_reveal' ? 'R' : 'W')
    // None since 6.4.5, when the legacy sign-in's identity.* went.
    assert.notEqual(builder, 'publicFn', id)
  }
  assert.equal(operations['apps.variable_reveal'][2], 'adminFn')
  assert.throws(() => bind('../settings', 'R'), { code: 'invalid' })
})
test('read and reversible change have distinct request identities', async (t) => {
  let theme = 'dark'
  const calls = await begin(t, (req) => {
    if (req.id === 'settings.save_theme') theme = req.input.scheme
    return Response.json({ version: 1, requestId: req.requestId, value: theme })
  })
  const original = await read()
  assert.equal(await save({ data: { scheme: 'light' } }), 'light')
  assert.equal(await save({ data: { scheme: original } }), 'dark')
  assert.equal(new Set(calls.map((c) => c.requestId)).size, 3)
})
test('deny ungranted writes before dispatch and respect server refusal', async (t) => {
  const calls = await begin(t, () => new Response(null, { status: 403 }), {
    ...session,
    allowed: ['settings.theme'],
  })
  await assert.rejects(save(), { code: 'denied' })
  assert.equal(calls.length, 0)
  await assert.rejects(read(), { code: 'denied' })
  assert.equal(calls.length, 1)
})
test('incompatible tabs cannot issue subsequent writes', async (t) => {
  const calls = await begin(t, () => new Response(null, { status: 412 }))
  await assert.rejects(read(), { code: 'stale' })
  await assert.rejects(save(), { code: 'stale' })
  assert.equal(calls.length, 1)
})
test('expired session invalidates permissions', async (t) => {
  const calls = await begin(t, () => new Response(null, { status: 401 }))
  await assert.rejects(read(), { code: 'sign-in' })
  await assert.rejects(save(), { code: 'stale' })
  assert.equal(calls.length, 1)
})
test('a controller that cannot say who asks does not end the session', async (t) => {
  let status = 503
  const calls = await begin(t, (req) =>
    status === 200
      ? Response.json({ version: 1, requestId: req.requestId, value: 'dark' })
      : new Response(null, { status }),
  )
  await assert.rejects(read(), (e) => e.code !== 'sign-in')
  status = 200
  assert.equal(await read(), 'dark')
  assert.equal(calls.length, 2)
})
test("a failed operation is told in the controller's sentence, and the session stays", async (t) => {
  let body = { error: 'The server refused this.' }
  const calls = await begin(t, () => Response.json(body, { status: 409 }))
  await assert.rejects(save(), { code: 'refused', message: 'The server refused this.' })
  await assert.rejects(read(), { code: 'refused', message: 'The server refused this.' })
  // Anything else in a failure is not ours to show: a write is then unknown.
  body = { error: { html: '<b>' } }
  await assert.rejects(save(), { code: 'unknown' })
  assert.equal(calls.length, 3)
})
test('lost write replies never trigger a replay', async (t) => {
  const calls = await begin(t, () => {
    throw new Error('lost')
  })
  await assert.rejects(save(), { code: 'unknown' })
  assert.equal(calls.length, 1)
})
test('a mismatched reply cannot satisfy a read', async (t) => {
  await begin(t, () => Response.json({ version: 1, requestId: 'other', value: true }))
  await assert.rejects(read(), { code: 'invalid' })
})
test('cancel before dispatch or while waiting', async (t) => {
  const calls = await begin(
    t,
    (_, signal) =>
      new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason))),
  )
  const ac = new AbortController()
  const response = read({ signal: ac.signal })
  ac.abort()
  await assert.rejects(response, { name: 'AbortError' })
  await assert.rejects(save({ signal: ac.signal }), { name: 'AbortError' })
  assert.equal(calls.length, 1)
})

test('reject an oversized or incompatible handshake', async (t) => {
  await assert.rejects(
    begin(t, () => null, { ...session, allowed: ['x'.repeat(65536)] }),
    { code: 'invalid' },
  )
  await assert.rejects(
    begin(t, () => null, { ...session, version: 2 }),
    { code: 'stale' },
  )
  await assert.rejects(save(), { code: 'stale' })
})
test('cancelling an in-flight write leaves its outcome unknown', async (t) => {
  const calls = await begin(
    t,
    (_, signal) =>
      new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason))),
  )
  const ac = new AbortController()
  const response = save({ signal: ac.signal })
  ac.abort()
  await assert.rejects(response, { code: 'unknown' })
  assert.equal(calls.length, 1)
})

test('a late reply cannot populate a new session', async (t) => {
  const pending = []
  await begin(
    t,
    (body) =>
      new Promise((resolve) => {
        pending.push(() =>
          resolve(Response.json({ version: 1, requestId: body.requestId, value: true })),
        )
      }),
  )
  const first = read()
  const second = save()
  await bootstrap()
  for (const reply of pending) reply()
  await assert.rejects(first, { code: 'stale' })
  await assert.rejects(second, { code: 'unknown' })
})
