import { createFileRoute } from '@tanstack/react-router'

// The League of Legends MCP server, at /mcp/league: a second, read-only
// server beside the control plane's (/mcp), so a game assistant is handed the
// game and nothing of the box. Same door, same token (host/mcp/http.ts); the
// tools are host/mcp/league.ts. Dynamic imports for the reason routes/mcp.ts
// gives.
const serve = async (request: Request): Promise<Response> => {
  const [{ handleMcpRequest }, { buildLeagueServer }] = await Promise.all([
    import('../host/mcp/http'),
    import('../host/mcp/league'),
  ])
  return handleMcpRequest(request, buildLeagueServer)
}

export const Route = createFileRoute('/mcp/league')({
  server: {
    handlers: {
      POST: ({ request }) => serve(request),
      GET: ({ request }) => serve(request),
      DELETE: ({ request }) => serve(request),
    },
  },
})
