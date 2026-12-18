import { describe, expect, it } from 'vitest'
import { controllerInput, runOnControllerSocket } from '../core/bridge'
import { viewHeader, viewResponse } from './view-inputs'

const NONCE = `view-${'a'.repeat(32)}`

function ask(headers: Record<string, string>, path = '/api/v1/claude', method = 'GET') {
  return new Request(`http://box${path}`, { method, headers })
}

// The view, reporting whether the controller fills its input.
const run = async () =>
  new Response(JSON.stringify({ filled: controllerInput('api.claude.feeds') }), { status: 200 })

describe('viewResponse', () => {
  it('runs the view under the named input and echoes the nonce', async () => {
    const response = await runOnControllerSocket(() =>
      viewResponse(ask({ [viewHeader]: NONCE, 'x-controller-inputs': 'api.claude.feeds' }), run),
    )
    expect(response.status).toBe(200)
    expect(response.headers.get(viewHeader)).toBe(NONCE)
    expect(await response.json()).toEqual({ filled: true })
  })

  it('asks plainly with no claim, or off the controller socket', async () => {
    const plain = await runOnControllerSocket(() => viewResponse(ask({}), run))
    expect(await plain.json()).toEqual({ filled: false })
    const outside = await viewResponse(
      ask({ [viewHeader]: NONCE, 'x-controller-inputs': 'api.claude.feeds' }),
      run,
    )
    expect(outside.headers.get(viewHeader)).toBeNull()
    expect(await outside.json()).toEqual({ filled: false })
  })

  it('refuses a malformed claim', async () => {
    const cases = [
      ask({ 'x-controller-inputs': 'api.claude.feeds' }),
      ask({ [viewHeader]: NONCE }),
      ask({ [viewHeader]: 'view-1', 'x-controller-inputs': 'api.claude.feeds' }),
      ask({ [viewHeader]: NONCE, 'x-controller-inputs': 'system.claude.feeds' }),
      ask({ [viewHeader]: NONCE, 'x-controller-inputs': 'api.claude.feeds,api.claude.feeds' }),
      ask({ [viewHeader]: NONCE, 'x-controller-inputs': 'api.claude.feeds' }, '/api/v1/apps'),
      ask(
        { [viewHeader]: NONCE, 'x-controller-inputs': 'api.claude.feeds' },
        '/api/v1/claude',
        'POST',
      ),
    ]
    for (const request of cases) {
      const response = await runOnControllerSocket(() => viewResponse(request, run))
      expect(response.status).toBe(400)
    }
  })
})
