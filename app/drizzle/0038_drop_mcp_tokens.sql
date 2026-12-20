-- 6.9.5: the app no longer serves MCP. The tokens live in the controller's
-- store (6.9.4), so the table and the handoff schema that fenced it go.
DROP SCHEMA IF EXISTS "mcp_token_handoff" CASCADE;--> statement-breakpoint
DROP TABLE IF EXISTS "mcp_tokens" CASCADE;
