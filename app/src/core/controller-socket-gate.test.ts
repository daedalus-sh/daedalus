import { mkdtempSync, rmSync } from 'node:fs'
import { createServer, type Server } from 'node:http'
import { connect } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import type { NodeHttp1Handler } from 'srvx'
import { toNodeHandler } from 'srvx/node'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { runOnControllerSocket } from './bridge'
import { dispatch } from './dispatch'
import { gate } from './request-gate'

// The controller's own requests on its socket (CONTROLLER_WEB_LEGACY), as the
// controller writes them, byte for byte, through the request gate the app
// runs and the same Node listener server.mjs puts on that socket. 6.5.4 went
// live with the gate answering these 403: the controller sends no proxy
// proof, and the gate consulted `openControllerRequest` only after the proof.

// agent/src/controller/api/apply/carry.rs `ask`: the one GET left (6.10.1).
const PREFERENCES =
  'GET /api/controller/preferences HTTP/1.0\r\nHost: localhost\r\nAccept: application/json\r\n\r\n'
// A POST to one of the controller's paths.
const post = (path: string, body: string) =>
  `POST /api/controller/${path} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`

const ANSWER = { theme: null }

// What core/dispatch.ts reads beyond the request: the session (a signed-in
// admin) and the operation table (one read, one admin write).
vi.mock('./authz', () => ({
  authorize: async () => ({ actor: { ok: true, value: 'owner' }, admin: true, role: 'guest' }),
}))
vi.mock('./legacy.gen', () => ({
  legacy: new Map([
    ['tab.read', { admin: false, read: true, call: async () => 'ok' }],
    ['apply', { admin: true, call: async () => 'ok' }],
  ]),
}))

beforeEach(() => {
  vi.stubEnv('PROXY_PROOF', 'p'.repeat(64))
  vi.stubEnv('READER_TOKEN', 'r'.repeat(64))
})

let dir: string | undefined
let server: Server | undefined
afterEach(async () => {
  vi.unstubAllEnvs()
  vi.restoreAllMocks()
  await new Promise((done) => (server ? server.close(done) : done(undefined)))
  server = undefined
  if (dir) rmSync(dir, { recursive: true, force: true })
  dir = undefined
})

/** A listener like server.mjs's: the gate, then what the route answers. */
async function listen(
  onControllerSocket: boolean,
  route: (request: Request) => Promise<Response> = async () => Response.json(ANSWER),
): Promise<string> {
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  const app = async (request: Request) => (await gate(request, async () => false)) ?? route(request)
  const fetch = (request: Request) =>
    onControllerSocket ? runOnControllerSocket(() => app(request)) : app(request)
  dir = mkdtempSync(join(tmpdir(), 'gate-'))
  const path = join(dir, 'legacy.sock')
  // server.mjs hands the same adapter to node:http, whose listener is HTTP/1.
  server = createServer(toNodeHandler(fetch) as NodeHttp1Handler)
  await new Promise<void>((done) => server?.listen(path, done))
  return path
}

/** Writes `raw`, reads until the app closes the connection. */
function exchange(path: string, raw: string): Promise<string> {
  return new Promise((done, fail) => {
    const chunks: Buffer[] = []
    const s = connect(path, () => s.write(raw))
    s.on('data', (c) => chunks.push(c))
    s.on('end', () => done(Buffer.concat(chunks).toString('utf8')))
    s.on('error', fail)
  })
}

/** apply.rs `body`: a 200, never chunked, as long as it says. */
function controllerBody(raw: string): string | undefined {
  const end = raw.indexOf('\r\n\r\n')
  if (end < 0) return undefined
  const [status = '', ...lines] = raw.slice(0, end).split('\r\n')
  const body = raw.slice(end + 4)
  const words = status.split(' ')
  if (!words[0]?.startsWith('HTTP/1.') || words[1] !== '200') return undefined
  for (const line of lines) {
    const [name = '', ...rest] = line.split(':')
    const value = rest.join(':').trim()
    if (name.toLowerCase() === 'transfer-encoding') return undefined
    if (name.toLowerCase() === 'content-length' && Number(value) !== Buffer.byteLength(body))
      return undefined
  }
  return body
}

describe('the controller’s requests on its socket', () => {
  it('reads the preferences carry: a 200 the controller can take, unchunked', async () => {
    const path = await listen(true)
    const raw = await exchange(path, PREFERENCES)
    expect(raw.split('\r\n')[0]).toMatch(/^HTTP\/1\.[01] 200 /)
    expect(JSON.parse(controllerBody(raw) ?? 'null')).toEqual(ANSWER)
  })

  it('no longer opens the Apply’s inputs or its fence, the controller’s own since 6.10.1', async () => {
    const path = await listen(true)
    for (const raw of [
      PREFERENCES.replace('/api/controller/preferences', '/api/controller/apply-inputs'),
      post('apply-inputs', '{}'),
    ]) {
      expect((await exchange(path, raw)).split('\r\n')[0]).toMatch(/ 403 /)
    }
  })

  it('no longer opens the machine-step path, gone with 6.3.6', async () => {
    const path = await listen(true)
    const raw = await exchange(path, post('machine-step', '{"id":"aoe.name"}'))
    expect(raw.split('\r\n')[0]).toMatch(/ 403 /)
  })

  it('is refused anywhere else on the socket: another path, another method', async () => {
    const path = await listen(true)
    for (const raw of [
      PREFERENCES.replace('/api/controller/preferences', '/settings'),
      PREFERENCES.replace('/api/controller/preferences', '/api/controller/preference'),
      PREFERENCES.replace('GET ', 'DELETE '),
    ]) {
      expect((await exchange(path, raw)).split('\r\n')[0]).toMatch(/ 403 /)
    }
  })

  it('is refused off the socket: the same bytes from a shared bridge', async () => {
    const path = await listen(false)
    expect((await exchange(path, PREFERENCES)).split('\r\n')[0]).toMatch(/ 403 /)
    expect((await exchange(path, post('apply-inputs', '{}'))).split('\r\n')[0]).toMatch(/ 403 /)
    expect((await exchange(path, post('machine-step', '{}'))).split('\r\n')[0]).toMatch(/ 403 /)
  })
})

// The browser's bootstrap as the controller forwards it (agent/src/service/
// web/mod.rs, Route::Bootstrap): rewritten to /api/controller/bootstrap, the
// allow-listed headers copied, then x-forwarded-host, x-forwarded-proto and
// x-controller-revision. hyper writes HTTP/1.1; `Connection: close` only so
// the exchange below ends with the answer.
const bootstrap = (lines: string[]) =>
  [
    'GET /api/controller/bootstrap HTTP/1.1',
    ...lines,
    'x-forwarded-host: daedalus.example',
    'x-forwarded-proto: https',
    'x-controller-revision: rev-1',
    'Connection: close',
    '',
    '',
  ].join('\r\n')

describe('the browser’s bootstrap, forwarded by the controller', () => {
  it('answers the headless browser’s reader: the reads it may make', async () => {
    // shot's reader socket sends only `host` and `x-reader-token`; the
    // controller inserts the token first and copies the host.
    const path = await listen(true, dispatch)
    const raw = await exchange(
      path,
      bootstrap([`x-reader-token: ${'r'.repeat(64)}`, 'host: daedalus.example']),
    )
    expect(raw.split('\r\n')[0]).toMatch(/^HTTP\/1\.1 200 /)
    expect(JSON.parse(bodyOf(raw))).toEqual({
      version: 1,
      revision: 'rev-1',
      allowed: ['tab.read'],
    })
  })

  it('answers a signed-in browser through traefik: its operations, signed in', async () => {
    const path = await listen(true, dispatch)
    const raw = await exchange(
      path,
      bootstrap([
        'host: daedalus.example',
        `x-proxy-proof: ${'p'.repeat(64)}`,
        'cookie: session=s',
        'user-agent: Mozilla/5.0',
        'accept: */*',
      ]),
    )
    expect(raw.split('\r\n')[0]).toMatch(/^HTTP\/1\.1 200 /)
    expect(JSON.parse(bodyOf(raw))).toEqual({
      version: 1,
      revision: 'rev-1',
      allowed: ['tab.read', 'apply'],
      signedIn: true,
    })
  })

  it('is refused with neither proof nor token, on the socket or off it', async () => {
    for (const socket of [true, false]) {
      const path = await listen(socket, dispatch)
      const raw = await exchange(path, bootstrap(['host: daedalus.example']))
      expect(raw.split('\r\n')[0]).toMatch(/ 403 /)
      await new Promise((done) => server?.close(done))
      server = undefined
    }
  })
})

/** An HTTP/1.1 answer's body, chunked or not. */
function bodyOf(raw: string): string {
  const end = raw.indexOf('\r\n\r\n')
  let rest = raw.slice(end + 4)
  if (!/\r\ntransfer-encoding: chunked/i.test(raw.slice(0, end))) return rest
  let out = ''
  for (;;) {
    const line = rest.indexOf('\r\n')
    const size = Number.parseInt(rest.slice(0, line), 16)
    if (!size) return out
    out += rest.slice(line + 2, line + 2 + size)
    rest = rest.slice(line + 2 + size + 2)
  }
}
