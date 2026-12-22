---
paths:
  - "app/**"
---

# daedalus — developing the control-plane app

React 19 + TanStack Router + Vite 8, pnpm 11, TS 6; Node ≥ 24 builds it and
nothing else. This is the box's admin UI; the NixOS module behind it is this
repo's `nix/stacks/daedalus/`.

The dev loop (what a change needs, what restarts what) and the
verification commands — the throwaway-container gate, `shot daedalus` for
pages under the SSO gate — are in the root `AGENTS.md`, which is always
loaded. They are not repeated here.

## Nothing the box runs is hidden

The operator's standing rule, and the one most often forgotten: daedalus gives
power over everything the box runs, so **every service a page fronts shows
its version, its changelog, its logs and its health** — not just the headline
one. "Service" means every container (the main one, its UI, its sidecars, its
exporter) and the box's own glue that serves it (bootstrap oneshots, timers,
exporters written as units). Concretely, when a module, stack or app gains or
changes a service:

- **Version + changelog:** a release source for each container in
  `modules/<id>/releases.ts` (GitHub `owner/repo`, or `host/owner/repo` for a
  Forgejo/Gitea forge — `lib/dashboard/github.ts`), and a `<Changelog>` board
  for each on the page, titled with the service's own name.
- **Logs:** a `LogBoard` for the main container and a `neighbours` entry for
  every other container and glue unit (`{ container }`, `{ unit }`, or
  `{ units: '<regex>' }` for a family such as per-tenant bootstraps), each
  with a `role` and a `note` saying when you would come looking there.
- **Health and state:** what the service itself reports (metrics, its own
  API), never inferred from a green unit.
- **Identity:** its icon in `app/public/` + `ICON_FILES`/`LABELS` in
  `lib/dashboard/service-groups.ts`, so System › Updates and every list
  show its face.

A service that runs and appears nowhere is a bug, the same as a broken page.

## Architecture map

No server runs this code. `controller-web/build.mjs` turns it into static
files, the controller (`agent/`) serves them and answers every operation.

- `src/routes/` — TanStack file-based routes. The HTTP endpoints an outside
  caller uses (`/mcp`, `/api/v1`, `/api/healthz`, the webhook, the images)
  are the controller's, in `agent/src/service/web/` and `agent/edge/`.
  **Three doors onto a flow, each for one kind of caller**: a page's
  operations, an agent's MCP tools, and the native app's `/api/v1` (whose
  contract is `ios/docs/api.md`). Each door authenticates its caller and calls
  the same code. No route is a "scriptable twin" of a button.
- `src/server/` — the operations a page calls, one file per area. Each is
  declared with `readFn`, `adminFn` or `publicFn` and holds types alone: the
  browser build replaces it with a call. **Adding one:** its entry in
  `agent/controller-core/catalog`, its answer in `agent/src/service/web/`, its
  declaration here, then `node controller-web/catalog.mjs --write`. The build
  fails on an operation only one side knows.
- **The dashboard modules — `src/modules/<id>/`**: one directory per category
  page, found by `import.meta.glob`, never listed. Each holds `manifest.ts`
  (label, lede, rail `order`, the tabs with the `nix` module ids each fronts),
  `releases.ts` when it fronts containers, `data/` (the types of each tab's
  answer) and `view/` (`index.tsx` exports `views = defineViews(manifest,
  { <tab>: Component })`, one file per tab). A tab without its view is a
  compile error. The answers are `agent/src/service/web/boards/`, `daily/` and
  `infrastructure/`.
- `src/host/`, `src/core/`, `src/lib/` — the types of what the controller
  answers and the pure helpers pages share. `src/host/controller/generated/`
  is written by `agent/gate.sh gen`; never edit it. `src/host/schema.ts` and
  `drizzle/` are the record of the old Postgres database.
- `src/host/boundary.test.ts` fails when a file reaches a `node:` module, the
  database, `process.env` or `import.meta.env.VITE_*`.

## Data-flow rules

- **The controller reads the box; a page asks the controller.** A new host
  fact is an extension of the matching snapshot script in
  `nix/stacks/daedalus/host/` or of an `/export` domain
  (`nix/platform/export.nix`), and its path reaches the controller through
  `nix/stacks/daedalus/controller-facts.nix`.
- **Never hardcode a hostname, an address, a version or a token.** The files
  are built once for every box. A component reads the box's identity with
  `useSite()` (`lib/site-context.tsx`), filled from the root route's answer.
- Writes to the box go through ONE door, the controller's `root.run`
  (ARCHITECTURE.md "The root helper"). A short verb answers with its outcome
  and a button waits on it with `components/root-action.tsx` `useRootAction`;
  a long one answers once its unit has started, and its page follows the
  verb's status. A `running` status whose run has ended reads as failed,
  never by a clock.
- Never retry a write whose answer was lost: say so, and read the state again.
- **Stages are three rungs, spelled out in exactly one place — the
  `APP_STAGES` tuple in `lib/stage.ts`**: `off` → `lab` → `live`, shown as
  Off, Lab and Public. A new app is not a rung: it is created at Lab or Public
  with `awaitingImage`, its first build runs, and one Apply creates it, so
  `stage !== 'off'` never means an app can be reached.
- The create form (`routes/apps.new.tsx` + `lib/readiness.ts`) **reports; it
  does not gate**. A missing image is the expected state of a new app.

## Style

Match the existing code: no client-side secrets, tables/tiles composed from the shared UI primitives already
in `src/components/`. Comments follow the repo rule: only constraints
the code can't show.

Anything visual — a component, a route, a stylesheet — has its own
rule: **`.claude/rules/daedalus-ui.md`**, which loads alongside this
one. Tailwind v4 + shadcn over runtime-swappable tokens; the cascade
layer order is load-bearing, colour literals are banned outside
`theme.css`, and `src/styles.css` only ever shrinks.
