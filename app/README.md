# daedalus — the browser UI

React 19, TanStack Router, Tailwind v4 + shadcn. `pnpm build` makes static
files (`../controller-web/`), which the controller serves; nothing here runs
on a server.

- `src/server/**` declares the operations a page calls. The controller
  answers them (`../agent/src/service/web/`); the declarations are their
  types.
- `src/host/**`, `src/core/**` and `src/lib/**` hold the types and the pure
  helpers the pages share.
- `src/host/schema.ts` and `drizzle/` describe the old Postgres database,
  which nothing here opens.

Elsewhere: [`../AGENTS.md`](../AGENTS.md) for the dev loop,
[`../CONTRIBUTING.md`](../CONTRIBUTING.md) for the checks,
[`../.claude/rules/`](../.claude/rules/) for the architecture map and the UI
rules, and `pnpm-workspace.yaml` for adding a dependency.
