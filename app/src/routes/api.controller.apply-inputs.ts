import { createFileRoute } from '@tanstack/react-router'
import { onControllerSocket } from '../core/bridge'

// The controller's read of what an Apply needs from this app (wave 6.5.4,
// host/apply-inputs.ts). Only on the controller's socket, only a bare GET:
// the controller's web door never forwards an outside `/api/controller/*`.
export const Route = createFileRoute('/api/controller/apply-inputs')({
  server: {
    handlers: {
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
