// The MCP door's vocabulary, as pure data, for the Settings › Developer
// panel that mints tokens in the browser. The controller serves the tools
// (agent/src/service/web/mcp.rs, since 6.9.5) and holds the tokens; the app
// only shows them. What a scope reaches is server/mcp-tools.ts, from the
// declarations.

/**
 * What a token may reach.
 *
 * Two values and no more. `read` reaches the read tools below; `write` is
 * those plus the mutations, each already fenced by the same host-side
 * gates as the button it mirrors. There is deliberately no per-tool scope:
 * every write ends at a root verb the host guards on its own, so
 * splitting the token would be a security story the mechanism does not back.
 */
export const MCP_SCOPES = ['read', 'write'] as const
export type McpScope = (typeof MCP_SCOPES)[number]

/** A token row as the panel lists it — never the token, which no longer exists. */
export type McpTokenRow = {
  id: string
  label: string
  scope: McpScope
  createdAt: string
  lastUsedAt: string | null
  revokedAt: string | null
}
