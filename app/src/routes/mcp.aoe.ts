import { createFileRoute } from '@tanstack/react-router'

// The Age of Empires II MCP server, at /mcp/aoe: a read-only server
// beside the control plane's (/mcp) and League's, so a game assistant is handed the
// game and nothing of the box. Same door, same token (host/mcp/http.ts); the
// tools are host/mcp/aoe.ts. Dynamic imports for the reason routes/mcp.ts
// gives.
const serve = async (request: Request): Promise<Response> => {
  const [{ handleMcpRequest }, { buildAoeServer }] = await Promise.all([
    import('../host/mcp/http'),
    import('../host/mcp/aoe'),
  ])
  return handleMcpRequest(request, buildAoeServer)
}

export const Route = createFileRoute('/mcp/aoe')({
  server: {
    handlers: {
      POST: ({ request }) => serve(request),
      GET: ({ request }) => serve(request),
      DELETE: ({ request }) => serve(request),
    },
  },
})
