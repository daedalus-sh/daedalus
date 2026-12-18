import { createFileRoute } from '@tanstack/react-router'
import { onControllerSocket } from '../core/bridge'

// One step of a machine decision the controller hands back once it owns the
// machines (wave 6.3.4, host/machine-steps.ts). Only on the controller's
// socket; the controller's web door never forwards an outside
// `/api/controller/*` that is not an operation.
export const Route = createFileRoute('/api/controller/machine-step')({
  server: {
    handlers: {
      POST: async ({ request }) => {
        const headers = { 'cache-control': 'no-store' }
        if (!onControllerSocket() || new URL(request.url).search !== '') {
          return new Response(null, { status: 404, headers })
        }
        const { handedStep, inspectHandedStep, inspection, runHandedStep } = await import(
          '../host/machine-steps'
        )
        const body: unknown = await request.json().catch(() => null)
        // A step that lost its answer, asked about: read, never run again.
        const asked = inspection(body)
        if (asked !== null) {
          try {
            return Response.json({ value: await inspectHandedStep(asked) }, { headers })
          } catch (e) {
            console.warn(
              `machine-step inspect ${asked.step.step} failed: ${e instanceof Error ? e.message : String(e)}`,
            )
            return new Response(null, { status: 500, headers })
          }
        }
        const step = handedStep(body)
        if (step === null) return new Response(null, { status: 400, headers })
        try {
          const { makeCtx } = await import('../core/ctx')
          const value = await runHandedStep(await makeCtx(), step)
          return Response.json({ value: value ?? null }, { headers })
        } catch (e) {
          console.warn(
            `machine-step ${step.step} failed: ${e instanceof Error ? e.message : String(e)}`,
          )
          return new Response(null, { status: 500, headers })
        }
      },
    },
  },
})
