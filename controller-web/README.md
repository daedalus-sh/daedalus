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

## Private comparison on NixOS

Set `fleet.daedalus.webStage = "private"` with the matching local image. The
controller serves a frozen Nix build on a separate owner-only Unix
socket. No proxy route or callback is enabled by this option. The comparison stage adds a private address and callback. The primary
stage exchanges the two Host rules without changing the service the
GitHub webhook calls. Return to comparison to swap back. The build
directory names the revision. Refresh the pnpm dependency hash in
`nix/pkgs/controller-assets.nix` when the lock changes.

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
