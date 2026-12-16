# Controller browser build

With Node 24 and the frozen dependencies installed in app, run
`node controller-web/build.mjs` from the repository root. The command runs
the client tests, generates routes, type-checks the browser entry and writes
`app/dist/controller`. Run it after the production build, which cleans dist.
The browser build itself starts no server.

The temporary tree reuses the existing pages, router, components and CSS.
It replaces the document shell and generates browser functions with the
original TypeScript signatures. The legacy handlers supply types only.
The build checks the function inventory and the separate HTTP handlers
against operations.json and routes.json. Each operation records its module,
export, legacy access builder and read/write mode. Keep both access and mode
explicit. A sensitive read can still require admin access. Streams, redirects,
files, phone calls and webhooks keep their own HTTP contracts.

## Test protocol

The fixture answers same-origin GET /operations/bootstrap with version 1,
revision and an allowed list of operation IDs. A POST to /operations/{id}
carries id, version, revision, requestId and optional input. A successful
reply echoes version and requestId with a value. This checks the envelope.
The private adapter additionally enforces payload validation, origin and session checks,
authorization and revision checks before dispatch. Never use the browser
permission list as proof of access. Never replay an uncertain write.

Run `node controller-web/browser.mjs app/dist/controller` in a test environment
with Playwright and Chromium available. It intercepts the browser's requests
and supplies synthetic data at controller.invalid. It needs no credentials.
This exercises the rendered client. Live sign-in, integration routes and
comparison with the running service require the private Rust adapter.

## Operation catalog

The migration declarations live in `agent/controller-core/catalog`. Change
them with the corresponding adapter. Run `node controller-web/catalog.mjs
--write` to refresh the browser bindings and Swift phone IDs. The same
command without the flag checks regenerated files and compares endpoint
names, methods and scopes to the existing phone and MCP implementations.
The browser build checks the original server function signatures. These
are migration types. Legacy handlers still own domain validation.

The recorder is off by default. The Rust example accepts only a theme
choice on standard input and returns a closed fixture on standard output.
It cannot capture arbitrary request bodies, headers or other operations.
Run from agent with `cargo run -p daedalus-controller-core --example replay
-- record`, then pass that output to the same example with `-- replay`.

## Private controller on NixOS

Set `fleet.daedalus.privateWeb = true` with the matching local image.
Rust serves the frozen React build on an owner-only Unix socket. The
edge relay receives traffic on a dedicated internal bridge. Its original
allocation name remains stable across the migration. It has no separate
browser hostname or OIDC callback.

On this deployment the Node process skips the client asset index and
rejects page and server-function requests on both listeners. The server
bundle still supplies the compiled operation registry, authentication,
jobs and integrations. The signed GitHub webhook goes directly to the
API service. The primary private router goes to the controller edge.
Hosts without this option retain the existing application entry point.
For rollback restore the matching host configuration and engine pin together.

Refresh the pnpm dependency hash in `nix/pkgs/controller-assets.nix`
when the lock changes.

Rust checks the configured host, origin, request ID, revision, size and
browser operation before dispatch. It passes integration routes through
with their existing caller policies. The private Node listener marks its
own async context. A request header cannot opt into it. The original
proxy proof and sign-in are still required for protected browser calls.
The application runs the same server function middleware, including
validation, audit and the admin guard. The bootstrap list is advisory.
Missing responses to writes are ambiguous and must never be retried
automatically.

After the ordinary application build, run `node scripts/test-bridge.mjs`
from app to exercise the compiled handlers against synthetic requests.
The agent gate covers the Unix transport, including a dropped connection.

### Browser log viewer

Selecting `viewer.loki` separately from historical queries enables the
controller's POST-only `/api/log-viewer` resource. It is Rust-owned and
has no Start route. A signed-in administrator with the same origin and
proxy proof can request one applied source, a literal filter, a fixed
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
