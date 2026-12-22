# Contributing

Daedalus runs on the machine it manages: a Rust controller (`agent/`), NixOS
modules (`nix/`) and a browser UI (`app/`, built by `controller-web/`). No
Node process runs anywhere; Node only builds the UI.

## The UI

```
cd app
pnpm install --frozen-lockfile --registry https://registry.npmjs.org/
pnpm lint && pnpm typecheck && pnpm test && pnpm build
```

`corepack enable` first if you don't have pnpm; `packageManager` pins the
version, and `engineStrict` makes Node 24 a hard requirement. What pins a
tarball is the lockfile's integrity hash, not the host that served it, so any
mirror will do. The 7-day `minimumReleaseAge` is checked on every install.

None of the four opens a database or a socket, and the clone stays clean:
`routeTree.gen.ts` and `dist/` are gitignored. Every package the build uses is
a `devDependency`, because nothing is resolved at run time.

`pnpm build` runs `controller-web/build.mjs`: Vite over a temporary copy of
the source in which each server operation (`app/src/server/**`) is replaced
by a call to the controller. It writes `dist/controller`, static files with
hashed names, and refuses an operation the controller's catalog does not list. A host builds the same files as
`nix/pkgs/controller-assets.nix`; the controller serves them. The
configuration of a box is never in them: the page asks the controller.

A change to `app/pnpm-lock.yaml` also changes the `pnpmDeps` hash in that nix
file; the build names the new one.

## The controller and the rest

`agent/gate.sh` and `session-host/gate.sh` are the Rust checks, and `nix fmt`
with `nix flake check` the nix ones. Each runs from a fresh clone with no
host. The controller's own tests answer every page's operations from recorded
fixtures, so most changes need no box.

What a checkout cannot do is Apply, deploy, build an app or update an image:
those are root verbs whose host half is the NixOS module in
`nix/stacks/daedalus/`. Review such a change as code plus a test.
