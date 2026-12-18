import { mkdtempSync, rmSync } from 'node:fs'
import { createServer, type Server } from 'node:http'
import { connect } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import type { NodeHttp1Handler } from 'srvx'
import { toNodeHandler } from 'srvx/node'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { runOnControllerSocket } from './bridge'
import { gate } from './request-gate'

// The controller's own requests on its socket (CONTROLLER_WEB_LEGACY), as the
// controller writes them, byte for byte, through the request gate the app
// runs and the same Node listener server.mjs puts on that socket. 6.5.4 went
// live with the gate answering these 403: the controller sends no proxy
// proof, and the gate consulted `openControllerRequest` only after the proof.

// agent/src/controller/api/apply.rs `fetch`.
const APPLY_INPUTS =
  'GET /api/controller/apply-inputs HTTP/1.0\r\nHost: localhost\r\nAccept: application/json\r\n\r\n'
// agent/src/service/web/machine_writes.rs, around STEP_PATH.
const machineStep = (body: string) =>
  `POST /api/controller/machine-step HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`

const INPUTS = { version: 1, apps: [] }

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
async function listen(onControllerSocket: boolean): Promise<string> {
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  const app = async (request: Request) =>
    (await gate(request, async () => false)) ?? Response.json(INPUTS)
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
  it('reads the Apply’s inputs: a 200 the controller can take, unchunked', async () => {
    const path = await listen(true)
    const raw = await exchange(path, APPLY_INPUTS)
    expect(raw.split('\r\n')[0]).toMatch(/^HTTP\/1\.[01] 200 /)
    expect(JSON.parse(controllerBody(raw) ?? 'null')).toEqual(INPUTS)
  })

  it('hands a machine step back', async () => {
    const path = await listen(true)
    const raw = await exchange(path, machineStep('{"id":"aoe.name"}'))
    expect(raw.split('\r\n')[0]).toMatch(/^HTTP\/1\.[01] 200 /)
  })

  it('is refused anywhere else on the socket: another path, another method', async () => {
    const path = await listen(true)
    for (const raw of [
      APPLY_INPUTS.replace('/api/controller/apply-inputs', '/settings'),
      APPLY_INPUTS.replace('/api/controller/apply-inputs', '/api/controller/apply-input'),
      APPLY_INPUTS.replace('GET ', 'DELETE '),
    ]) {
      expect((await exchange(path, raw)).split('\r\n')[0]).toMatch(/ 403 /)
    }
  })

  it('is refused off the socket: the same bytes from a shared bridge', async () => {
    const path = await listen(false)
    expect((await exchange(path, APPLY_INPUTS)).split('\r\n')[0]).toMatch(/ 403 /)
    expect((await exchange(path, machineStep('{}'))).split('\r\n')[0]).toMatch(/ 403 /)
  })
})
