# n8n

Workflow automation.

* **An edit is a draft.** The API and the MCP server write the draft of a
  workflow, and its schedule runs the published version, so a change does
  nothing until it is published. `versionId` and `activeVersionId` differ
  while a draft waits. A temporary state (a wide date window, a step switched
  off) must be published to run, so choose one that does no harm if left.
* It has two unrelated kinds of key, told apart by their `aud`: `public-api`
  for `/api/v1`, one scope per resource, and `mcp-server-api` for the MCP
  server. Neither works in the other's place, and a 403 is about one endpoint.
* The community edition has no single sign-on. `hooks.js` of
  cweagans/n8n-oidc adds it, at the commit the site names. It reaches into two
  files of n8n's own, so check it at every update. Its request carries no PKCE
  challenge. The password page stays at `/signin?showLogin=true`.
* `env.sops` holds `N8N_ENCRYPTION_KEY`, which also signs the hook's state.
* The image comes from docker.io: ad blockers often block docker.n8n.io.
* The three `N8N_RUNNERS_…` and `N8N_COMPRESSION_…` limits are today's
  defaults, written down because a later release lowers them. Python is off
  because the image has none. One proxy sits in front (`N8N_PROXY_HOPS`).
