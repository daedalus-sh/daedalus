# Controller browser build

With Node 24 and the frozen dependencies installed in app, run
`node controller-web/build.mjs` from the repository root. The command runs
the client tests, generates routes, type-checks the browser entry and writes
`app/dist/controller`. Run it after the production build, which cleans dist.
The browser build itself starts no server.

The temporary tree reuses the existing pages, router, components and CSS.
It replaces the document shell and generates browser functions with the
original TypeScript signatures. The app's server functions supply types only.
The build checks the function inventory and the separate HTTP handlers
against operations.json and routes.json. Each operation records its module,
export, access builder and read/write mode. Keep both access and mode
explicit. A sensitive read can still require admin access. Streams, redirects,
files, phone calls and webhooks keep their own HTTP contracts.

## Test protocol

The fixture answers same-origin GET /operations/bootstrap with version 1,
revision and an allowed list of operation IDs. A POST to /operations/{id}
carries id, version, revision, requestId and optional input. A successful
reply echoes version and requestId with a value. This checks the envelope.
The controller additionally enforces payload validation, origin and session checks,
authorization and revision checks before dispatch. Never use the browser
permission list as proof of access. Never replay an uncertain write.

Run `node controller-web/browser.mjs app/dist/controller` in a test environment
with Playwright and Chromium available. It intercepts the browser's requests
and supplies synthetic data at controller.invalid. It needs no credentials.
This exercises the rendered client. Live sign-in, integration routes and
comparison with the running service require the private Rust adapter.

## Operation catalog

The operations are declared in `agent/controller-core/catalog`. Change
them with the corresponding adapter. Run `node controller-web/catalog.mjs
--write` to refresh the browser bindings and Swift phone IDs. The same
command without the flag checks regenerated files and compares endpoint
names, methods and scopes to the existing phone and MCP implementations.
The browser build checks the original server function signatures. The
controller's handlers own domain validation.

## Private controller on NixOS

Set `fleet.daedalus.privateWeb = true` with the matching local image.
Rust serves the frozen React build on an owner-only Unix socket. The
edge relay receives traffic on a dedicated internal bridge. Its original
allocation name remains stable across the migration. It has no separate
browser hostname or OIDC callback.

On this deployment the Node process serves no page, asset or server
function, and the controller never calls it. The signed GitHub webhook goes
directly to the API service. The primary private router goes to the
controller edge. Hosts without this option retain the application entry point.
For rollback restore the matching host configuration and engine pin together.

Refresh the pnpm dependency hash in `nix/pkgs/controller-assets.nix`
when the lock changes.

Rust checks the configured host, origin, request ID, revision, size and
browser operation and decides it by its own session. An unknown operation or path is a 404.
The bootstrap list is advisory. Missing responses to writes are ambiguous
and must never be retried automatically.

### Browser log viewer

The controller's POST-only `/api/log-viewer` resource. A signed-in owner
with the same origin can request one applied source, a literal filter, a fixed
window and optional live updates. Phone, MCP and automation credentials
do not authorize this resource. Log text stays out of the URL and cache.

The controller and metrics reader each check the source. Each page has a
fresh ID and each read checks the current owner before and after fetching.
The first NDJSON record is a bounded history page. Subsequent records
carry sequenced events and an explicit gap flag. The stream ends on
disconnect, failed checks, slow catch-up or after 55 minutes. Live polling
leaves two seconds for ingestion. Late arrivals can still be missed.
Use a fresh history read for retrospective investigation.

Removing the selection restores the Grafana frame on reload. Sources
outside the registry, including private bridge logs, keep their frames.
