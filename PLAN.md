# Daedalus: the plan to 1.0

Daedalus runs a home server on NixOS and manages it from one place: the
services it runs, the apps you build, and the other computers in the house.
This file says where it is going and what is still missing. What has
landed is in git history, `ARCHITECTURE.md`, `BUILDS.md` and the component
READMEs. An item here is missing; an item not here is done or was decided
against (see "Not in 1.0").

The work is developed on one reference host, a server in daily use. Every
change lands on it first and is checked there before the next one.

## Where it ends up

The north star: your own cloud at home, under your control.

```
Browser → Rust Controller serving React ↔ enrolled Nodes
              site · people · operations
              target-specific deployment
```

- **One Daedalus installation per platform.** Join a site as a Node, or
  create a site on a host that supports the Controller role. A host can
  also contribute resources by choice. A browser needs no installation.
  NixOS is the reference host. The next Controller target is a signed-in,
  awake Mac. Node support can expand independently.
- **The site is data.** Daedalus writes JSON under `site/`, the engine
  builds the system from it, and hand-written NixOS lives in one folder.
- **One format, four kinds.** Everything the box runs is a module. A person
  meets it as one of four kinds, each in its own place in the app.
- **People sign in directly.** Machine enrollment is independent.
- **No screen is lost.** Each has a row in a table, and its old path is
  removed only when the row passes.

The stack stays: NixOS, Rust, React, WireGuard, Cloudflare, traefik,
Pi-hole, Pocket ID, Lemonade. The one addition is a SQLite file inside the
box's agent.

### Installing it

- **The box:** one `init` command on a fresh NixOS. It asks a few
  questions, writes the site, makes the box's keys, builds, and prints a
  private setup URL and one-time owner code. It needs no image digest, no secret and no domain.
- **The web UI** needs no installation. Enroll a Node separately to offer
  local resources. The Node dashboard keeps working offline.
- **Everything after is in the app,** as a list of steps. Each step belongs
  to a module and carries its direct link and exact values.
- **A command line too.** Every action is also a command on the box,
  generated from the same declarations as the app's calls.
- **The box is stated, not detected.** `init` makes a machine the box. The
  Join option enables the Node role on a contributor.

| To get | It needs |
|---|---|
| The box, managed at home | A NixOS host and a browser |
| Remote management | Private connectivity such as an existing VPN |
| A domain with certificates | A domain and a Cloudflare token |
| Apps open to anyone | A Cloudflare tunnel |
| A port the tunnel cannot carry | A forwarded port and dynamic DNS |
| Deploy on push | A GitHub App |
| One login across apps, for other people | Pocket ID |

### The site

```
/etc/nixos
├── flake.nix                    written once by init, about 15 lines
├── flake.lock                   managed
├── hardware-configuration.nix   written once
├── site/                        managed: Daedalus writes these
│   ├── site.json                identity, addresses, mail, people
│   ├── infrastructure.json      for each role: its provider, or off
│   ├── modules.json             every module's switch, settings and parts
│   ├── network.json             exits, and each container's reach, sign-in, exit and intercept
│   ├── nodes.json               machines and their per-machine settings
│   ├── storage.json             data roots, datasets, replication
│   ├── images.lock.json         pins that differ from the engine's tested set
│   ├── apps.json                your own apps
│   └── vault/                   secrets, one value per file
├── modules/                     the owner's: private modules
└── custom/                      the owner's: plain NixOS
```

- **Managed and owned are separate folders.** Every managed file says so
  on its first line.
- **The nix that reads the JSON is the engine,** a pinned input that an
  update replaces whole. Daedalus never writes nix.
- **What the box should be is in git alone.** What happened (history,
  queues, people and devices) is in the agent's store, on a snapshotted
  dataset.
- **One schema per module** drives the form in the app, the check before
  Apply, and the values nix reads. Files carry a version and are migrated
  at update.
- **The engine ships a tested set of image pins.** The site's lock file
  holds only the differences.

### Built in, a setting, or installed

| Kind | Examples | In the app |
|---|---|---|
| Core | The agent, the site and Apply, people and devices, the container runtime, secrets, updates | No switch |
| Infrastructure | The proxy, home DNS, sign-in for apps, public access, remote access, outbound VPN, intercept, the database, monitoring, mail | Settings › Infrastructure and Settings › Network |
| Feature | The deploy platform, model hosting, Claude Code, runners, game readers | Settings › Features, for the box or per machine |
| App | Photos, home automation, media, books, tools for Claude | The catalog |

Infrastructure is a **role** with a fixed interface, filled by a
**provider**. Other modules say what they need ("a database", "sign-in")
and never name the provider. Switching a provider, or an optional role
off, is a setting. "Plugin" is kept for a module written by someone else,
later.

### The backend

- **Three processes on NixOS.** `core` holds the site, people and
  devices, modules and machines. It serves React and the same-origin API.
  `edge` handles webhooks, MCP and service calls. It has no direct path
  to root or to machines. It runs in a container and talks to `core`
  over a local socket. `root` runs a fixed table of verbs.
- **Apply and the updates are state machines in `core`,** tested against a
  fake host. What stays in shell is a handful of steps with no branches.
- **TypeScript stays for the screens** and the code that shapes data for
  them. Anything that decides, holds a secret, or serves something other
  than a screen is Rust.
- **One declaration per call** serves the browser, native companion, MCP and
  the command line.
- **Lighter.** Opening the control panel today needs Node, Postgres,
  traefik and Pocket ID, about 900 MB together. The agent alone is about
  22 MB.

### The app and signing in

- **One web controller.** Reuse the same React build on each host. Keep
  administration private by default. Opening the UI requires no desktop
  viewer. An optional host window shares the web UI and can close while
  the service keeps running.
- **Independent access.** Preserve existing sign-in during migration.
  Prove browser sign-in and local recovery without an external identity
  provider or paired device before retiring legacy access.
- **Native companions.** Keep machine controls local and preserve the
  existing phone API, tunnel and background reporting.

### One private network

The goal is one private network of machines. Each contributes capabilities,
runs its assigned work and communicates with authorized peers. The owner
chooses one eligible machine to coordinate changes. Gateway, compute,
ingress and storage placement remain independent.

Start on a private LAN. Preserve existing WireGuard access. Allow a direct
service connection only for its approved consumer and operation. Keep
administration off that path. Test with the Controller asleep and a
separate gateway awake. Existing services can continue within their grants.
New grants and site changes wait. No automatic election or public relay
dependency. Moving the Controller is future work. It must preserve site
identity and prevent the former writer from resuming.

### Where applications run

Separate the application from the host and from its public or private
route. The site owns desired placement. The selected runtime owns the
workload. The ingress provider owns publication. On NixOS these can
still be applied together as one generation. Keep rootless Podman there.

Every app module must declare its deployment requirements in the shared
manifest. Move common workload configuration out of handwritten Nix.
Identify any remaining platform-specific operations and refuse unsupported
targets explicitly. A readable catalog entry alone cannot pass the migration
check. Verify the generated NixOS result before retiring each former definition.

For other hosts, first test a single Docker Compose project generated
from an eligible module. Preserve storage identity and refuse unsupported
requirements before applying anything. A route-only edit should leave an
unchanged workload running. A multi-host Docker cluster would own its
own scheduling and networking. Evaluate it separately if needed.

### Reaching the box, and leaving it

- **Inbound.** Every hostname and port has a reach: `home`, `public`, or a
  forwarded `port`. Sign-in is a field beside it.
- **Outbound.** A VPN config is loaded once and becomes an **exit**, one
  container per config. A container, or a whole app, names the exit it
  leaves through. Intercept is a switch per container.
- **One record per container** behind both. Bridges, firewall rules,
  routes, DNS records and probes are derived from it.

### Per machine, or for all

- **Each setting has a scope.** A per-machine one has a default and an
  override per machine, kept in `nodes.json`. The box is a machine too.
- **A change that touches only machines applies at once,** with no rebuild.
- **A machine can refuse.** Each keeps its own list of what the box may ask
  of it.

## The phases

Phase 4 is deployed on the reference host. Integrated checks remain open.
4B exercises role and peer contracts in fixtures. 4C moves app workloads
into checked manifests. Phase 5 has started with an isolated [React build](controller-web/README.md). The current web service remains live.

| # | Phase | What it gives |
|---|---|---|
| 0 | Safety net | One command that says the host is whole, a test of every screen and action, every way back used once |
| 1 | Specs | Seven short documents that fix the shapes: the files, the manifest, the network record, the calls, who may do what, the processes, the screens |
| 2 | Lean site | A host's own nix shrinks to `flake.nix` and a folder of real exceptions. Everything else is JSON under `site/` |
| 3 | Networking | One record per container. Exits on bridges. Reach, sign-in, exits and intercept are site data |
| 4 | Modules | One format for everything the box runs, with its kind, its role and its needs. Outbound VPN, intercept and the AI gateway become engine providers |
| 4B | Site and peer contracts | One owner-selected Controller, independent machine roles and private service paths |
| 4C | App manifests | Migrate every app definition, verify runtime parity and track required native behavior |
| 5 | Web controller | Shared React build, Rust controller foundation, private API, browser parity and cutover |
| 6 | Rust takes over | Migrate operations and phone compatibility, then retire Node.js |
| 6M | Mac Controller | Prove a standalone site using a model on a Windows Node |
| 6P | Optional portability trials | Test generic Linux, then WSL 2 independently of release |
| 6D | Optional application deployment trials | Prove one portable Compose application before considering an external cluster |
| 6N | Optional remote connections | Compare private routes and an embedded transport before selecting one |
| 6T | Future Controller transfer | Rehearse a planned handoff with the previous writer stopped |
| 7 | Onboarding | `init`, and a fresh install proven in a VM, from nothing to a signed-in owner |
| 8 | Release | Nothing of any one host in the engine, versions a host can follow, the first tag |
| 9 | Landing | Explain supported roles with a verified end-to-end example |

Two lines of work run side by side: the nix line (phases 2 to 4) and the
Rust, UI and app line (phases 5 and 6). They meet where a page's calls are
declared in its module's manifest, and where the new screens edit the data
of phases 3 and 4.

Phase 5 starts with the standalone React build (5.1). The Rust foundation
(5.2) adds processes, storage, operation dispatch and the comparison recorder.
Then serve the UI privately (5.3), compare both builds (5.4), switch the
existing hostname (5.5) and retire server rendering (5.6).

The areas of phase 6, read-only first:

| Area | What moves to Rust |
|---|---|
| 6.0 | Metrics and log queries, and our own log view with a live tail |
| 6.1 | Reads from each service's API, through calls the module declares |
| 6.2 | Outside feeds: changelogs, versions, GitHub Actions |
| 6.3 | Machines: registry, policy, models, runners, sessions, games |
| 6.4 | People and devices become the authority |
| 6.5 | The site: draft, diff, history, Apply |
| 6.6 | Screens for infrastructure, network, the catalog and features |
| 6.7 | Updates: images, versions, Claude Code, the engine |
| 6.8 | The deploy platform: apps, builds, deploys, the webhook |
| 6.9 | MCP and native phone compatibility |
| 6.10 | Node removed; `app/` renamed to `ui/` |

If the work runs late, a late area stays answered by Node, and 1.0 waits
for it. What may move past 1.0 first: the screen for agent releases, the
outbound allow-list enforced, two of the three
providers moving into the engine. What cannot move: anything that leaves
two paths alive. Node's removal is 1.0.

## How a change lands

- **The smallest change that leaves the host complete.** Each one is
  checked by a whole-host census before and after, and by its own checks.
- **New beside old, then switch, then delete.** Both exist only for the
  length of the move. The end state has one path.
- **State moves in steps:** copy and compare, switch the readers, stop
  writing the old place, delete. A snapshot comes first.
- **Red means back.** A failed check whose cause is not clear within 30
  minutes is rolled back first and diagnosed afterwards.
- **A way in is never changed while it is the only one.**
- **`main` can always land.** It holds only finished work.
- **Machines one at a time.** An agent release reaches one machine first.
- **Specs first.** No phase starts before the specs it needs are approved.
- **New features wait for Rust.** Nothing new is added to the Node
  backend. A fix lands; a feature is written under "Held" below and built
  once, on Rust. `.claude/rules/feature-hold.md` is the rule for agents.
- **No exception without a name.** A change that cannot use the shared
  record or a role's interface is listed as a declared variant.

## Held

### Held features

The numbers are stable; code cites them. Each is a control-plane feature,
so it is built once, in the phase 6 area named.

| # | Feature | Area | When |
|---|---|---|---|
| 1 | A preview for every branch of an app: its own address and its own copy of the database | 6.8 | After 1.0 |
| 5 | Choosing in Settings where the box gets its UI and agent | 6.10 | The question changes once there is no Node image |
| 6 | Machines as providers, what remains: counters per model, a switch for a fixed address, power verbs, telemetry on macOS without spawning tools | 6.3 | After 1.0 |
| 7 | A site commit carries the name of the person who pressed Apply | 6.5 | One small change after the area |
| 9 | App secrets: turn a variable into a secret, rotate the ones the box makes, build-time and preview scopes | 6.8 | After 1.0 |
| 10 | What every app must do, published as small packages on the box's own mirror | 6.8 | After 1.0 |
| 11 | Runners on the box and on Windows, their own account on a Mac, metrics and mail | 6.3, 6.8 | After 1.0 |
| 12 | A module's dependents, shown before it is switched off | 6.6 | In the area |
| 13 | Agent releases kept ready on each machine and applied from the box; the box's own System page drawn from the same reports as any machine | 6.3 | The first in the area, the second after 1.0 |

Noted since the hold began:

| Feature | Area | When |
|---|---|---|
| A switch on the box for each machine's game readers | 6.3 | In the area |
| Share visual components where useful while retaining offline Node controls | Native companion | After 1.0 |

A held feature that is small is built as its own change after its area
lands, never inside the port: a port is compared with Node, and a new
feature would spoil the compare. A large one waits for after 1.0. A row is
deleted when its feature lands.

### Not held by the rule

These are not control-plane features. They wait for the program to end,
because nothing else moves under a change in flight.

- **2. A check after every app's deploy.** A browser driver that signs in
  and runs the app's core loop. Most apps have only the deploy's HTTP
  check.
- **3. End-to-end suites that need a seeded database.** Waits on feature 1
  (a preview is the seeded database) or feature 11 (a runner).
- **4. A Git server on the box,** mirroring each repo to and from GitHub,
  so pushes, review and CI go on when GitHub is down.
- **8. Feature flags from a self-hosted service,** wired per app: a
  namespace and a client token injected, and the preview sets the
  evaluation context.
- **14. Lemonade managed by the agent, what remains.** On Windows: a
  reboot mid-install resuming, a failed verify rolling back, Start, Stop
  and the always-on switch pressed from the page. On macOS and Linux,
  install and power are compile-checked only. A stale "not answering" was
  once shown on first view.

### Parked

Not planned. Each has a place it would go, so nothing built now closes the
door on it.

| What | Where it would go |
|---|---|
| A NixOS image of our own | Its content is `init` |
| An SDK and a marketplace | Plugins: modules from outside the engine, with permissions they ask for |
| Tailscale beside WireGuard | A second provider of remote access |
| A relay for a house behind carrier NAT | The same role |
| Model runtimes other than Lemonade | A second provider for model hosting |
| T3 Code on machines | A per-machine feature |
| A tunnel for the whole phone, not only for Daedalus | The phone app |

## Still owed

### Owed to the operator

1. **The first tag.** One act, when the operator chooses (phase 8).

### Open question

- **`--init` by default in `mkRootlessContainer`.** A Node process as PID 1
  never reaps orphaned grandchildren, and two containers on the reference
  host have hit that (a pid ceiling, a pile of zombie browsers). The apps
  platform already uses `--init`. Making it the default is one line that
  touches every container.

### Engine polish

- **Agent tests that read the machine.** Three tests (the saved policy,
  the Claude login, the tray's poll of the running service) see the real
  agent when they run on a machine that has one, so the workflow skips them
  on a self-hosted Mac. Give each a temporary state directory and drop the
  skip.
- **The tunnel under a closed window.** smoltcp ignores the ACK in a
  segment that arrives outside a closed receive window, so a tunnel
  consumer that stops reading until its own write completes can stall
  until `TCP_TIMEOUT`. Audit the controller link's read/write pattern over
  the tunnel, or fix it upstream.
- **Local development behind the request gate.** A laptop run answers 403
  to anything without `X-Proxy-Proof` (CONTRIBUTING.md), so a plain browser
  needs a header extension. A dev-only proxy that adds the proof would fix
  it.
- **CodeQL for Rust** (`agent/`, `session-host/`) beside the TypeScript and
  Actions queries in `ci.yml`. More of the code is Rust every area.
- **The long forms.** Over 150 lines and worth splitting by section: the
  create wizard, AppsList, Settings › Network, OperatorSecrets,
  ExternalApps, Tasks, McpTokens, and `modules/system/view/updates.tsx`
  (allowlisted in `src/file-size.test.ts` until it splits).
- **TypeScript, for the screens:** `as` casts that hide narrowing;
  `satisfies` for config objects and exhaustive checks; branded types for
  app names, hashes, build ids and node ids; assess
  `exactOptionalPropertyTypes` and `isolatedDeclarations`.
- **For the port of the build path (area 6.8):** log when a running build
  is re-adopted after a restart; put the superseded count in the webhook's
  log line; stream the build log mid-stage, not only at stage boundaries.

### Documentation

- **Root verb payloads.** The verbs in `ARCHITECTURE.md`'s root helper
  table have no reference beyond the code and each script's validation.
- **A runbook for the build pipeline** beyond `BUILDS.md`: a hung build, a
  forced rebuild, reading the log, cancelling.
- **An install guide** for someone else's box (phases 7 and 8).

### Verification owed

- **No secret in logs.** `lib/redact.test.ts` covers error text and the
  `secret-set` verb. Nothing asserts that no vault value or verb secret
  appears in status files, build logs or stdout. Write it as a
  fixture-driven test and run it in CI; carry it into the Rust backend.
- **The break-glass drill** (phase 0) and **the fresh-box rehearsal**
  (phase 7).
- **Standing practice:** a closure diff and the census after every nix
  change; container truth, not unit state; browser drivers with their
  events read before their pictures; an authorization test beside every
  new write.

### Security residuals

Known and accepted, not forgotten:

- A build step that escapes its sandbox lands as `buildkit`, the daemon
  user, which can see the registry push credential the build session
  passes. Mitigations: a rootless user namespace, the egress fence, and a
  `builder` account with no delete permission.
- A repo's own mise cache can carry files into its next `railpack
  prepare`. A per-build cache copy or a throwaway uid would close it.
- A hostile base image's ONBUILD cache mounts are invisible to the scan.
  Theoretical while every app builds with Railpack.
- A renamed repo should be followed by its id, not its name. The clone and
  three GitHub links still resolve by name.
- The builds dataset is mounted `nofail`, so a failed mount is silent
  until the hourly check mails.
- The control plane's container writes one directory that host units
  read (`/boards`). It could be a controller call, leaving the container
  no writable host path (the workspace icons became the controller's in
  6.8.6). The container goes in area
  6.10.
- A stolen machine key is a stolen link: its holder can report as that
  machine and receive its commands, not run arbitrary ones, as long as "no
  shell" holds. Revoking the key in Settings › Machines ends it.

## Not in 1.0

Multiple domains or non-wildcard certificates; a second provider for the
proxy, sign-in or DNS (the slots exist); plugins from other authors; an
installer ISO or nixos-anywhere; third-party app stores; Cloudflare
Access; creating a Cloudflare account or Zero Trust org (no public API);
the registrar API (beta); generated secrets stored as sops; non-flake
configs; a site repository separate from the config; Mermaid rendered on
the website; the box ending the device link itself (wg-easy stays); a
certificate to sign the Windows agent. After looking at Coolify: no second
container engine, no control plane whose desired state lives outside git,
no one-container-per-database model.

## Risks

- **The port stalls half-way.** Each area ends by deleting its Node code,
  so stopping at any point leaves one working system, not two halves.
- **The census passes over a broken host.** That is why the screen walk
  and the flows exist, and every miss becomes a new check.
- **The manifest grows into nix written as JSON.** It gets no conditions
  and no templates.
- **The network record becomes a second language over podman.** Its
  choices are closed lists, and what podman forces is a named variant.
- **The agent's store holds what git cannot rebuild:** people, devices,
  history. It sits on a snapshotted dataset, and the phase 7 rehearsal
  restores it.
- **The screens need the box.** The app keeps its last copy and a local
  page that says what is unreachable.
- **Previews (feature 1) run branch code with a copy of production data**
  on the same box. The preview env allowlist and the fork-approval gate
  must exist before previews are on by default.
- **The weekly `flake.lock` bump can move nixfmt** and leave the config
  treefmt-dirty, which fails `nix flake check`. Check after every bump;
  `nix fmt -- --ci` writes before it fails.
