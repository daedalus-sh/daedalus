import { createFileRoute } from '@tanstack/react-router'
import { onControllerSocket } from '../core/bridge'

// The controller's read of what an Apply needs from this app (wave 6.5.4,
// host/apply-inputs.ts). Only on the controller's socket, GET for inputs and POST for the publication fence;
// the controller's web door never forwards an outside `/api/controller/*`.
export const Route = createFileRoute('/api/controller/apply-inputs')({
  server: {
    handlers: {
      POST: async ({ request }) => {
        if (!onControllerSocket() || new URL(request.url).search !== '')
          return new Response(null, { status: 404 })
        if (request.headers.get('content-type') !== 'application/json')
          return new Response(null, { status: 400 })
        const { readCapped } = await import('../lib/read-capped')
        const { applyGate } = await import('../lib/repo/deploy-gate')
        try {
          const bytes = await readCapped(request.body, 256)
          if (
            bytes === null ||
            !(await applyGate(JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes))))
          )
            return new Response(null, { status: 400 })
          return Response.json({ ok: true }, { headers: { 'cache-control': 'no-store' } })
        } catch {
          return new Response(null, { status: 503 })
        }
      },
      GET: async ({ request }) => {
        if (!onControllerSocket() || new URL(request.url).search !== '') {
          return new Response(null, { status: 404 })
        }
        const { applyInputs } = await import('../host/apply-inputs')
        return Response.json(await applyInputs(), { headers: { 'cache-control': 'no-store' } })
      },
    },
  },
})
