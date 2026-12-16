import handler, { createServerEntry } from '@tanstack/react-start/server-entry'
import { onControllerSocket, runOnControllerSocket } from './core/bridge'
import { selfAuthenticating } from './core/request-gate'
import { withSecurityHeaders } from './core/security-headers'

// The server entry: what a build emits as `dist/server/server.js`. The default
// export is TanStack Start's own fetch handler with the security headers on
// what it answers (core/security-headers.ts); the named exports
// are for server.mjs, which starts the process's background work once it
// listens and stops it, and the pool, when it is told to stop. Dev mode loads
// host/background.ts itself (vite.config.ts) and uses only the default export.

const privateResource =
  /^\/(?:api\/(?:controller\/[^/]+|auth\/.+|app-icon\/[^/]+|deploy-shot\/[^/]+|shot-run\/[^/]+\/[^/]+|grafana-embed|profile-picture)|settings\/github\/callback)$/

const app = createServerEntry({
  fetch: async (...args: Parameters<typeof handler.fetch>) => {
    // Keep the generated handler registry for private dispatch. Neither
    // listener needs page rendering or the public server-function adapter.
    if (process.env.CONTROLLER_API_ONLY === '1') {
      const path = new URL(args[0].url).pathname
      if (!selfAuthenticating(path) && !(onControllerSocket() && privateResource.test(path))) {
        return new Response(null, { status: 404 })
      }
    }
    return withSecurityHeaders(await handler.fetch(...args))
  },
})

export { start as startBackground, stop as stopBackground } from './host/background'
export { closeDb } from './lib/repo/pool'

export default app
export const controllerFetch = (request: Request) => runOnControllerSocket(() => app.fetch(request))
