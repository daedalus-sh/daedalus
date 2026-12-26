# How daedalus works

daedalus is a control plane for one machine. It runs *on* the machine it
manages, as one process: the controller, the agent on the box, a sandboxed
service of the operator's. It serves the browser its pages and answers them,
and it holds no root. What it has instead is one door: a root helper that
starts one of a fixed list of verbs. A verb is an existing systemd unit; what
the controller may say about it is a value from a list nix wrote, or a payload
the unit validates.

That constraint is the whole design. Everything below is a consequence of it:
the engine decides, the host executes, and the boundary between them is a
verb table nix renders rather than an API. A compromised control plane can
ask for the few things the host knows how to do, and nothing else.

The machine is a NixOS box, so "act" mostly means: write a file into a git
repository, commit it, and run `nixos-rebuild switch`. The system's real source
of truth is that repository, not daedalus's database. daedalus is an editor for
it that happens to have a dashboard attached.

No Node process runs. The pages are static files built from `ui/` with the
engine, and the control plane has no image.

- **[BUILDS.md](BUILDS.md)** — how a `git push` becomes a running container.
- **[CONTRIBUTING.md](CONTRIBUTING.md)** — checking a change with no box.
- **[nix/README.md](nix/README.md)** — the NixOS side: how a host imports the engine.
- **[PLAN.md](PLAN.md)** — what is still missing; what landed is in git history.

---

## The box at a glance

Where a request enters, and what actually touches the machine.

```mermaid
flowchart LR
  Browser["operator's browser"]
  GH["GitHub<br/>daedalus-server App"]
  CF["Cloudflare Tunnel"]
  Traefik["traefik<br/>websecure :443, cfweb :8888"]
  PID["pocket-id<br/>OIDC"]

  subgraph pod["rootless podman — the apps' account"]
    Edge["daedalus-edge<br/>the ingress adapter :8080"]
    Hook["daedalus-webhook"]
    Zot["zot<br/>the box's own registry"]
    Apps["the managed apps"]
  end

  Ctl["the controller, as the operator:<br/>the pages, their operations, sign-in,<br/>its SQLite store, the build scheduler"]
  Verbs[/"each verb's status file, root's"/]
  Snaps[/"snapshots of host state, read-only"/]

  subgraph root["systemd — root"]
    Helper["daedalus-root@: one helper per request"]
    Units["one unit per verb<br/>(the table under The root helper)"]
    SnapJobs["daedalus-*-snapshot timers"]
    DeployU["app-NAME-deploy.service / .timer"]
  end

  Nix["nixos-rebuild switch<br/>under the shared rebuild lock"]
  BK["buildkitd uid 350<br/>daedalus-build uid 351<br/>egress-fenced"]

  Browser --> Traefik
  GH -- "push via the hooks hostname" --> CF --> Traefik
  Traefik --> Edge -- "a unix socket" --> Ctl
  Traefik --> Hook -- "a signed push" --> Ctl
  Ctl -- "Home › Sign-in reads" --> PID
  Ctl -- "root.run" --> Helper -- "systemctl start" --> Units
  Units --> Verbs --> Ctl
  Units --> Nix
  Units --> BK -- "push sha-SHA + latest" --> Zot
  Units -- "systemctl start" --> DeployU
  DeployU -- "pull, restart only if the digest moved" --> Apps
  SnapJobs --> Snaps --> Ctl
  Ctl -- "check run + Deployment" --> GH
```

Two things worth noticing. The controller does not reach out and *take* host
state: timers write snapshots of it to files it reads, so a hung snapshot job
makes a page stale rather than making the controller hang. And the scheduler
that drives every build on the box is one loop in that process, restartable at
any moment.

---

## The root helper

This is the part to understand first, because every privileged thing daedalus
does goes through it.

```mermaid
flowchart TB
  subgraph op["the controller: the operator's service, sandboxed"]
    Engine["pages, operations, Apply, builds"]
    Rd[/"reads: the nix exports, the snapshots,<br/>each verb's status, the build logs"/]
    Sops["sops, with no age identity<br/>so it can encrypt and never decrypt"]
    Ctl["root.run, root.follow<br/>keeps every run's lines and outcome for an hour"]
  end

  subgraph priv["systemd — root"]
    H["daedalus-root@: checks the peer, reads ONE line,<br/>looks the verb up in nix's table"]
    U["the verb's oneshot unit, or a template instance<br/>with its run file as a credential"]
    Caps["may: commit and push as the operator<br/>nixos-rebuild switch under the rebuild lock<br/>start a deploy unit, reboot<br/>read the sops vault, sign as the GitHub App"]
  end

  subgraph fenced["unprivileged build users"]
    BU["daedalus-build uid 351<br/>runs ALL repository content"]
    BKU["buildkit uid 350<br/>its own subuid range"]
    Fence["an iptables chain matched on --uid-owner<br/>RETURN: the LAN host's :53 and :443, the public internet<br/>REJECT: every private range<br/>no jump loaded = both units refuse to start"]
  end

  Rd --> Engine
  Engine --> Sops
  Engine --> Ctl
  Ctl -- "daedalus-root.socket, the operator's, 0600" --> H
  H -- "systemctl start" --> U --> Caps
  U -- "setpriv, env rebuilt from nothing" --> BU
  BU -- "buildctl over a group-owned socket" --> BKU
  BU --- Fence
  BKU --- Fence
```

**The path.** A page's button or a tool calls `root.run {verb, selectors,
payload?, detach?}` inside the controller, which connects to `daedalus-root.socket`, a systemd socket the operator owns (0600,
`Accept=yes`, outside every container's mounts); systemd starts a fresh root
process for that one connection, `daedalus-agent root-helper`, with no
capabilities and a strict sandbox. The helper checks the peer's uid is the
operator's (`SO_PEERCRED`), reads one line, looks the verb up in a table nix
rendered from `fleet.daedalus.rootVerbs`, and runs `systemctl start` on the
verb's existing oneshot unit — each selector a value from a fixed list,
spliced into the unit name, never a path or a flag.

**Values no list can hold.** A repository slug or a variable name is a
*pattern* selector: an anchored regex nix declares and the helper checks
again, over a small character set with a length cap. A request body — a
sealed secret, the build request, an Apply's rendered files — is a *payload*,
capped per verb. Neither goes into a unit name or onto a command line: such a
verb names a template, `x@.service`, and the helper writes the selectors and
the payload to `/run/daedalus-root-runs/<run id>.json` (root's, 0600, created
exclusively without following a link) and starts `x@<run id>`, which gets the
file as a systemd credential and validates every field as if it were hostile —
it came from outside root. The file goes when the unit stops.

**The answer.** The unit's journal lines stream back as `root.progress`
events, and the journal carries the outcome too: a start job that failed is
`failed`; otherwise what the unit's one outcome entry says (`host/lib.sh`
`verb_done` / `refuse`: `DAEDALUS_OUTCOME` `done` or `refused`, taken only
when journald's own fields say the unit's run wrote it as root or the
operator, never by a line's text), or `done` with its last line
when it wrote none. A refusal exits 0 — it is not a failed unit — and the
journal, not an exit status, carries the word, because systemd forgets a
oneshot's exit status once it is inactive. The controller keeps every run's
lines and outcome for an hour (`root.follow`), so a page opened
mid-run reattaches. A long verb is asked with `detach`: the answer comes once
its unit has started, and no request is held for the run.

**What holds.**

1. **Nothing is replayed.** Nothing but a connection starts a verb: no path
   unit re-fires at boot, no file sits waiting to be read twice.
2. **One run of a verb at a time.** A unit already running is refused, never
   joined; every verb holds a lock in the run directory (its unit's, or its
   template's) from before its busy check until its answer, so two requests
   cannot both start it.
3. **The work outlives its caller.** It is the unit's: a switch that restarts
   the controller or the helper leaves it running, and a unit that
   rebuilds the system is never restarted by that rebuild
   (`restartIfChanged = false`).
4. **Root reads nothing the controller wrote.** The request is a run file only
   root can write, and the status a verb reports goes into a directory only
   root can write. What the controller does write has readers that run as the
   operator, never root.
5. **The host decides what is real.** A verb's status is the unit's word; a
   `running` status whose run the controller says has ended (or whose unit
   systemd says is not running) is reported as failed, never guessed from a
   clock.

**What the controller can and cannot reach.** It can *encrypt* a secret — it has
a sops binary with no age identity — and it can never read one back. It can ask
for a commit of a fixed set of filenames and nothing else: the Apply's
allowlist is `apps.json`, `nodes.json`, `site.json`, the two vault files, one
`vault/apps/<name>-env.sops` per app already in the committed registry (the
list is built host-side, never read from the request), `README.md` and the
`daedalus.json` provenance stamp. A register writes apps.json alone, and is refused
unless only the entries awaiting their first image change. It cannot run a
command, name a path, or choose a unit to start.

**The verbs** — THE list; `fleet.daedalus.rootVerbs` is its source, and
`status` reads it back with each unit's state.

| verb | unit | what it does |
|---|---|---|
| `status` | the helper's own read | every verb and its unit's state (a template's: whether an instance runs) |
| `reboot` | `daedalus-power` | restart the box; refuses mid-rebuild; there is no poweroff |
| `deploy {app}` | `app-<app>-deploy` | the app's own deploy now; a run the timer started is refused, not joined |
| `task-run {task}` | `app-<app>-task-<id>` | an app's scheduled task now; the value is `<app>-task-<id>`, one token per unit |
| `github-token` | `daedalus-github-token` | mint the installation token now; refuses inside its one-mint-a-minute throttle |
| `session-host-restart` | `daedalus-session-host-restart` | restart the session host: how a new build takes over, ending every live terminal |
| `updates-check`, detached | `daedalus-image-freshness` | look for newer versions of the pinned images, and of Daedalus where it follows releases, now rather than at the daily run |
| `build-cancel {app}` | `daedalus-build-cancel@<run>` | stop the build in flight, only when it is that app's; the app is a pattern, since a new app's first build runs before any rebuild could list it |
| `workspace-clone {repo, actor}` | `daedalus-workspace-clone@<run>` | clone, or fast-forward an existing clone, over the operator's SSH identity |
| `secret-set {app, action, key, actor}` + payload | `daedalus-secret-set@<run>` | merge or drop one key in `vault/apps/<app>-env.sops` and commit; the payload is the value sealed by the controller |
| `nodes-dhcp` + payload | `daedalus-nodes-dhcp@<run>` | the approved nodes' `dhcp-host` lines: kept beside the verbs' status, handed to pi-hole, FTL reloaded (daedalus-nodes.nix) |
| `runner-github` + payload | `daedalus-runner-github@<run>` | as the GitHub App: register one one-job runner on a repository and leave its config where only the controller reads it, or remove a registration; the token is narrowed to that repository and revoked in the same run |
| `build` + payload, detached | `daedalus-build@<run>` | build an app's image and start its deploy; status `build-status.json`, followed by the scheduler (BUILDS.md) |
| `apply` + payload, detached | `daedalus-apply@<run>` | write the managed files, commit, build, switch (or `test` under an engine override), roll back keeping the first error; the Apply loop, below |
| `register` + payload, detached | `daedalus-register@<run>` | commit apps.json entries that await their first image, and nothing else (every other entry must stay as it is); no rebuild |
| `nodes-file` + payload | `daedalus-nodes-file@<run>` | asked only by the controller's `nodes.write_file` (refused to `root.run`): commit the site/nodes.json the controller rendered from the nodes table, under the rebuild lock, if HEAD's file is still the base the rows were read after; that one path, nothing else; no rebuild |
| `image-update` + payload, detached | `daedalus-image-update@<run>` | move image pins: one commit, one rebuild, verify, revert on failure |
| `version-update` + payload, detached | `daedalus-version-update@<run>` | move a stack's version strings, snapshot its dataset, switch, verify, roll both back on failure |
| `engine-update` + payload, detached | `daedalus-engine-update@<run>` | move the lock to the newest release, or, following `main`, fast-forward the engine clone and move it there; build, switch, verify the control plane answers, revert if not, push |
| `tools-update` + payload, detached | `daedalus-tools-update@<run>` | change the list of tools (`site/tools.json`): ask each maker for the new version's fingerprints, commit, build and switch where this computer changes, revert on failure, push |

Every detached verb reports in `<verb>-status.json` under its run's id,
which the page that started it waits for.

---

## The two loops

Everything daedalus does is one of two shapes.

**Apply** turns an edit into a machine: store → rendered file → commit →
rebuild. It is how apps, settings, DNS, secrets and image pins all reach the
system.

**Build** turns a commit into a running container: webhook → queue → image →
registry → deploy. It is the subject of [BUILDS.md](BUILDS.md).

### The Apply loop

```mermaid
flowchart TB
  UI["Apps or Settings: the operator edits"]
  DBT[("the controller's store: apps, site draft")]
  Render["render the EXACT bytes"]
  Req[/"root.run apply, detached: the payload is<br/>{actor, summary, commit, files}"/]
  PathU["the controller, then the root helper"]
  Sh["daedalus-apply@RUN, root<br/>restartIfChanged = false"]
  Allow{"any payload file on the allowlist?<br/>apps.json, nodes.json, site.json<br/>vault/cloudflare-api-token.sops<br/>vault/github-app.sops<br/>vault/apps/NAME-env.sops, README.md, daedalus.json<br/>other names are skipped"}
  Prev["copy the current bytes aside,<br/>outside every container's reach"]
  Git["write verbatim, git add, commit<br/>as the operator, never as root"]
  Lock["take the shared rebuild lock"]
  Sw["nixos-rebuild switch"]
  Ok(["status: done, commit recorded"])
  Roll["restore the previous bytes, revert the commit<br/>rebuild again and keep the FIRST error<br/>because the rollback's own log ends in Done."]
  Bad(["status: failed, with the real error verbatim"])
  NixRead["nix reads the committed file"]

  UI --> DBT --> Render --> Req --> PathU --> Sh --> Allow
  Allow -- no --> Bad
  Allow -- yes --> Prev --> Git --> Lock --> Sw
  Sw -- "exit 0" --> Ok
  Sw -- "exit non-zero" --> Roll --> Bad
  Ok --> NixRead
```

An Apply runs only what was reviewed. The preview answers with a digest of its
plan (the checkout, the files under `site/`, the draft and every byte it
renders), each door sends it back, and the controller plans again under its
publication lock: a different digest starts nothing and answers the new list.
The controller's store holds one unsettled publication at a time, an Apply or a
registration.

The agent is deliberately dumb. It does not generate, transform or validate the
registry; every decision about shape is the controller's, where it is typed and
tested. What is left on the host is the part that genuinely needs the host: a
privileged rebuild, and git.

Two details that are easy to get wrong and expensive to relearn. A unit that
runs `nixos-rebuild switch` **must not be restarted by that switch** — an agent
whose own definition embeds a value it just changed will be SIGTERMed
mid-run, losing its verify and rollback phases and leaving a status stuck on
`running`. And the rollback must preserve the *first* error: rebuilding after a
revert succeeds, so a naive implementation reports `Done` for a failed Apply.

One switch changes the last step: while site.json names an engine override
(Settings › Developer), every Apply builds against that local engine clone and
activates with `nixos-rebuild test`, never `switch` — the lock is left alone and
a reboot undoes it.

**Store versus repository.** The store is the editing surface; the committed
file is the contract. Nix evaluation is pure and can never query a database, and
the repository has to stay sufficient to rebuild the machine from nothing. So
the store is a convenience: lose it and you lose history and preferences, not
the system.

---

## Inside the engine

```mermaid
flowchart TB
  subgraph client["the browser: static files from ui/, built by controller-web/"]
    Routes["src/routes, src/components<br/>src/modules/ID/view"]
    Srv["src/server: one typed call per action<br/>generated from the declarations"]
  end

  subgraph ctl["the controller: agent/"]
    Web["src/service/web: sessions, roles, every operation<br/>/mcp, /api/v1, /api/healthz, icons and shots"]
    Core["controller-core: every action, declared once<br/>deploy: the builder's queue and sweep"]
    Store[("store: SQLite")]
    Root["src/controller/root: root.run"]
  end

  Files[/"nix exports and snapshots"/]
  Net["Prometheus, Loki, GitHub, Cloudflare<br/>the services a page fronts"]

  Routes --> Srv -- "POST /operations/ID" --> Web
  Web --> Core
  Web --> Store
  Web --> Root
  Web --> Files
  Web --> Net
```

An action is declared once, in `agent/controller-core/src/operations/`: its
name, who may use it, whether it changes anything, what it takes and answers,
and where it is offered (the browser, the phone, an AI). The browser's functions
and their types, the AI's tool lists and the phone's names are made from it, and
one function (`agent/src/controller/admission.rs`) decides every caller: a
person, a device by its level, a token. `POST /operations/ID` takes a page's
session or a paired device's token. A device has the pages' actions and the
phone's: "look" reads what is no secret, "act" does what its person may. It
brings its own screens, so `GET /operations/bootstrap` also tells it every
action this box has (`offers`), and a screen needing another says to update. An action
nobody gave a role does not compile. The pages decide nothing: `ui/src/host/boundary.test.ts` fails if
one reaches a Node module, a database or an environment variable. Nothing about
the box is in the built files; a page asks for it
([controller-web/README.md](controller-web/README.md)).

---

## The MCP server

The third door, beside the pages and the `api.*` routes: `POST /mcp` (and one
server for each integration at `/mcp/<id>`), Streamable HTTP, answered by the
controller's web front (`agent/src/service/web/mcp/`), so an agent acts
through the control plane rather than around it.

**It is an adapter, not a second implementation.** Every read tool answers
with the read the corresponding page makes; every write tool goes through the
same operation and root verb the button does. So an MCP call can do nothing the UI cannot, and an MCP answer
cannot disagree with the page that mirrors it. The tools (`ui/src/lib/mcp.ts` is the whole catalogue):

| | |
|---|---|
| reads | `apps.list`, `apps.get`, `builds.list`, `builds.get`, `builds.log`, `deployments`, `images.freshness`, `dns.records`, `site.get`, `apply.preview`, `health`, `versions.pending` |
| writes | `build.now`, `build.cancel`, `deploy.trigger`, `image.update`, `apply`, `apply.discard`, `provider.install`, `provider.power`, `provider.always_on`, `version.update` |

`apply.preview` is the diff an Apply would carry, computed by the very function
Apply computes it with, and committing nothing. `apply.discard` is the Apply bar's Discard: the site draft dropped, each app's registry edit undone, nothing rebuilt. Two resources —
`ARCHITECTURE.md` (this file) and `BUILDS.md` — are served so an agent can read
the design before acting (the controller reads them from the store path in
`DAEDALUS_MCP_DOCS`).

**Authentication is a scoped token, and nothing else.** An agent cannot complete
a passkey redirect, so `/mcp` takes no session. Instead the request
carries `Authorization: Bearer dmcp_…`, which is hashed and matched against a
SHA-256 digest in the controller's store **before any work** — no body parse and no tool dispatch. Fail-closed
in every direction: absent, unknown, malformed and revoked tokens all answer the
same 401, and with no token minted the endpoint refuses everything rather than
becoming open. The token value exists once, at mint, in Settings › Developer;
the store never holds it.

**Three levels, on the action itself.** Each action is declared with the word
that says what it does (`agent/controller-core/src/operations.rs`): `read`
changes nothing, `write` changes something, `asks` needs a person to say yes to
each use (it deletes for good, gives or takes access, handles a secret, or
stops the server). There is no action without one. A person at a screen just
said yes; an assistant has no way to ask yet, so it is refused what asks first,
whatever its token.

**Tools come in groups.** `/mcp` holds the server's own and `/mcp/<id>` an
integration's. A call reaches the tools of the address it came to and no other.

**Two scopes.** A `read` token reaches the tools that read; a `write` token
those that change something too. Every tool is registered for both, so a read token can still
*see* what a write token would reach and the refusal happens at the call rather
than hiding inside "unknown tool".

**Authorization is the token, deliberately and narrowly.** An MCP request has no
session at all, so the human gate would refuse every tool call. The answer is
not a bypass flag on that gate: the controller's MCP gate
(`agent/src/service/web/mcp/gate.rs`) proves the token and hands the actor it
names to the one write path, which records it.

**What a write is recorded as** is the token's LABEL, namespaced: a build queued
through `/mcp` says `mcp:claude-code`, never "unknown operator". Naming the
holder at mint time is what makes that trail worth having. One made through an
integration's tools says `mcp/<id>:<label>`, and Activity names the group.

**Every call is written down**, reads too, in the controller's log
(`service/web/audit.rs`): who, through which group, the tool, its level, how it
went, how long and how much. Never the arguments or the answer. What a person or
a device changes is written the same way.

**The ceremony survives.** `fleet.imageUpdates.<c>.ceremony` names what else an
update takes down (`majorCeremony`: what a move to a new major takes), and the
Updates panel arms its button only when the operator types the pin's name.
`image.update` enforces the same predicate
(the panel's is `lib/image-ceremony.ts`) on a `confirm` argument — an
agent is precisely the caller that gate exists for. `version.update` asks the same of a game server: its `confirm` is the game's name, because the move restarts a server players are on and a newer version converts its world for good.

**Two ways in.** `/mcp` itself is LAN-only: daedalus is `stage = "lab"`, with no
Cloudflare tunnel route and no public name, and the token is checked before
any work whoever dials it. A host may also put the tools on its LLM
gateway, behind a sign-in, which presents tokens the box generates: a
write-scoped one for `/mcp` alone (`MCP_GATEWAY_TOKEN`, recorded as
`mcp:gateway`), and one for each integration (`MCP_<ID>_TOKEN`) that opens its
own address alone and changes nothing unless it has a tool that does. A virtual key
reaches a gateway server only when granted, so that is the host's decision per
key, and it never hands a client these tokens.

---

## The other machines

One Rust agent (`agent/`) runs on every machine. On the box it is the
controller (`daedalus-controller.service`, as the operator): the control
plane itself, and the end every other machine's agent links to: one outbound TLS 1.3 connection per machine,
each side pinning the other's ed25519 key (the trust boundaries below). A
machine reports its status document and telemetry up that link; the
controller keeps the desired set — every approved or revoked key, with
its policy — in its store. It never dials a machine. A provider a machine offers (a Lemonade model server) is read by
that machine's agent and reported the same way, and installed, updated,
started and stopped by it on the controller's verbs (`nodes.provider_install`,
`nodes.provider_power`); the controller keeps LiteLLM's routes in step with it
through LiteLLM's own API, and an unread catalog keeps them as they are.
A model name that was given to computers leads from LiteLLM back to the
controller, which picks one of them for each request.

The wire types are defined once, in Rust: `agent/gate.sh gen` generates the
TypeScript the pages read into `ui/src/host/controller/generated/`.
[agent/README.md](agent/README.md) is the agent's own
mechanics; [session-host/README.md](session-host/README.md) is santree's
remote projects, which ride the same keys.

---

## Phones and tablets

A phone or tablet running the native app (`ios/`) is a node like the others:
its own ed25519 key, one link to the controller, a card on
Settings › Machines and a place in the System picker. It is a *light* one
(`ui/src/lib/agent/light.ts`; what makes it so is its OS, `ios` or `ipados`).
It runs no Claude, no provider and no session host, the box holds it to a
policy of nothing (`lightPolicy`), and it is connected only while its app is
open. So for it "not connected" is the normal state: the pages say when it
was last seen, Machine Link Down never fires for it (`alert_link` is always
off), nothing nix builds reads it (it is left out of `site/nodes.json`), and
the box keeps what it last said about itself, because the controller forgets
everything else on a restart.

**One that joined with a code is no row of the machines table**, so nothing
that decides, hosts or sends for a machine can see it. Its last facts are kept
beside its grant (`enrollment_device_facts`, written on each report), and
leave with it: revoking or leaving deletes them. The controller hands them out
as rows of the same shape (`phones.list`, `link/grants.rs`), and the web lists
those after the machines (`service/web/nodes.rs`), so the list, the page, the
System picker, the watch and `/api/v1` are the ones an older phone has. Whoever
sees the machines sees it; its level and its Revoke are an owner's, from their
own list (`access/phones.rs`). It has no `policy`: it goes by the name it was
approved with, and its watch by the name it reports. A phone from before codes
is a machines row still, its facts in `nodes.device`.

**Its watch is not a node.** An Apple Watch holds no key, no tunnel and no
link: its watchOS app hands its facts to the iPhone app, which reports them
inside its own telemetry sample (`Telemetry.accessories`: kind, name, model,
watchOS version and build, battery, storage, and when the watch read
them). The controller keeps at most four per sample, with the phone's
document, and the box keeps them with the phone's other facts
(`device.accessories`); a sample lists them whole, so one without the
watch is a phone without one.

**It is drawn as a machine all the same**, and only drawn
(`ui/src/lib/agent/accessory.ts`). Its id is its phone's with `.watch`
after it — one watch per phone, the first a sample lists — and it exists
exactly while the phone is approved and its kept facts list a watch. The
three places a machine is shown derive it from the phone's row they already
hold: Settings › Machines gives it a row under its phone (what it is, "via
<phone> · reported N ago", and its display name, the one thing the box holds
about it: `watchName` in the phone's `policy`, written by
its own operation, with no sync after it), the System picker gives it an
entry and a page (Watch and watchOS, `lib/dashboard/accessory-system.ts`),
and `/api/v1` lists it after its phone (`kind: 'accessory'`, `via`) and
answers `/machines/<phone id>.watch`. Nothing that acts on machines can come
by it — the readers of the `nodes` table (the desired set, the providers and
the gateway, the DHCP lines, `site/nodes.json`, the runners, the metrics
targets, santree) return rows, and a watch has none; a test pins the files
that import `accessory.ts`. It takes no command, has no policy and no
Revoke: it leaves with its phone.

**It joins with a code and one approval** (`agent/src/service/web/access/enrollment.rs`,
`agent/src/controller/enrollment/tickets.rs`). "Add a device" shows a QR code: the
box's address, its key's fingerprint and a one-use secret that lives five
minutes. The app makes its own keys, checks the box's key against the code, and
only then sends the secret with its own key. The box draws a nonce, both sides
show the same six digits, and the owner approves that exact key with their
password. Until then nothing is stored and no tunnel exists. The app then runs
the signed invitation (`agent/core/src/invitation.rs`), which makes the tunnel
and the API token. A computer's app joins the same way, by the link instead of
the picture (one conversation for both: `agent/core/src/joining/talk.rs`), and
may ask for no tunnel; it then reaches the box on its own network alone. The
device's level, "look" or "act", is stored with its grant and read at every
request.

**The box is its own authority on who joined.** Three parts must agree before
the controller starts: a record only root can write
(`/var/lib/daedalus-enrollment`), a stamp renewed with every grant and
withdrawal (`/var/lib/daedalus-enrollment-witness`), and the store. The first
two are outside every snapshot, so a restored store cannot bring back a right
that was withdrawn. A new box makes all three at the controller's first start
(`agent/src/controller/first_start.rs`), only when none of them exists; with
some missing it stops, names them, and `daedalus-access-repair` is the way
on. Without an authority no machine links.

**Its data path is `/api/v1`** (`agent/src/service/web/phone.rs`), JSON over HTTPS
through that tunnel: the third door onto the flows, beside the pages'
operations and the agents' MCP tools, and an adapter like the MCP server —
every route calls the loader or flow the matching page calls, so a ceremony
refuses there in the same words. [ios/docs/api.md](ios/docs/api.md) is the
contract the app is written from.

---

## The data model

The control plane's data is one SQLite file, the controller's store
(`agent/store`, and `agent/deploy/src/ledger.rs` for the apps, their builds,
deploys and webhook deliveries). One process opens it. The machines, the people
and their sessions, the MCP tokens, the site draft, the Apply and update runs
are there too; the site itself is `site/` in the configuration's git.

Two rules carry the load. At most one build per app and lane is queued, which is
what makes "a newer push supersedes an older queued build" true. And a webhook
delivery's id is kept in the same transaction that queues its build, so a
redelivered push is ignored.

The store is bounded by the scheduler's hourly sweep
(`agent/deploy/src/scheduler.rs`): deliveries go after 7 days, a finished
build's detail after 30 (the row stays), deploys after a year.

---

## Trust boundaries

| Boundary | What crosses it | What holds |
|---|---|---|
| Internet → engine | GitHub webhooks only, over the tunnel, on one hostname and one path | HMAC over the raw body, verified before anything is believed; a body cap enforced while streaming; the delivery id inserted before any work |
| Somebody at a new home → its owner | The first name, with a passkey or a password | Only a code of this home, good once and for a few minutes, makes an owner. It is given to the person who installed Daedalus, on that computer (`agent/src/controller/home.rs` `door`), or by a command of the server's user. The page of a home that a computer keeps itself listens to nobody else: loopback alone, and the system names the user at the other end. On the network there is the link's one port, which answers only keys this home let in, and a phone that was met by a code is there for its join alone |
| Operator → engine | Every page and action | The controller's own sign-in (`agent/src/service/web/access.rs`), which decides each operation by the person's role, bar the self-authenticating paths in the rows below. The controller listens for the pages on a unix socket only the ingress adapter and the headless browser are given. A GET carrying the reader token, a machine-minted secret, reads with no identity, and only when traefik's proof (`X-Proxy-Proof`) is absent, so no request from outside can use it |
| Agent → engine | The MCP tools at `/mcp`, on the LAN or through the host's LLM gateway behind a sign-in | A scoped bearer token, matched by the controller against a SHA-256 digest in its store before any work; fail-closed with none minted; writes are recorded under the token's label |
| Browser or phone → an app of the home | An app on one of the home's computers, at `http://<app>.localhost` (`agent/src/node/front/`), over the direct line by way of the home when it is on another | Closed unless one function said yes (`decide.rs`), asked at both ends. On the computer itself: the system names the user at the other end of the loopback connection, `Host` must be the app's own name (a name bound anew in DNS opens nothing), and `Origin` and `Sec-Fetch-*` refuse whatever another website asks for beyond a link. From another computer: its line's key, and the home lets only approved computers speak; from a phone, its key on the link. Apps have a name each, so no cookie of one reaches another. The app's own port is reached by the agent alone. "Also on my home network" opens one app to that network and nothing more |
| Browser → an app's own computer (built, not used yet) | A session as a signed note, for one app of one home, twelve hours at most (`agent/core/src/note.rs`) | The sign-in computer's signature, checked with its public key alone, so it holds while that computer is off. A signed list of ended sessions refuses a removed person at once where it arrives; a computer that hears nothing lets them in until the note ends |
| Machine → controller → engine | Each machine's one link to the controller — the agent on the box, TCP 7788 on the LAN | TLS 1.3 with each side pinning the other's ed25519 key (the machine's pin from its install line or a later `pair`, which only an administrator can run — the app runs it elevated behind the OS's own prompt, and the agent's local socket has no pairing method, so a local non-admin cannot hand a machine's service to a controller of their own; nothing is trusted on first use, and a machine without a pin stays unpaired and dials nobody); an unknown key waits `pending` with no right and nothing stored, both sides showing six digits made from the two proven keys and a random value the controller draws after the proof; an owner compares them, types their password and approves exactly the key shown, which writes its row and its enrollment grant in one witnessed transaction. A revoked or withdrawn key, and any key while the records do not read, is refused, not made to wait. An approved machine may ask for its own keep-awake, Claude Remote Control and santree OFF (`policy_request`: absolute values, at most ten a minute) — never santree on, which the controller refuses; santree on is an admin's, on Settings › Machines, through a consent dialog that shows the machine and its full key, the controller re-checking the key shown, the row's approval and the session host. The controller writes only the keys asked for and sends the policy again: the machine changes nothing itself |
| Machine → session host | santree's protocol v1 — terminals, argv exec, file writes — from santree on a machine through the agent's local santree socket, piped by the agent over its own TLS connection to the box's session host, TCP 7789 on the LAN and the system VPN | **santree.sock: the installing user's processes (any of them) → node key → root on the box**: an admitted node key is a login as the operator, who has NOPASSWD sudo. The socket serves root and the user who installed the agent (recorded from `sudo` at install), never whoever holds the console; the agent pins the host's key, which the controller hands it from the host's status file. TLS 1.3 with each side pinning the other's ed25519 key; the host admits only the keys in the allow-list file the controller writes in its own directory (approved nodes whose policy turns santree on; missing or untrustworthy = nobody), re-read every second, and a node that leaves it loses its connections and the PTYs it opened. Revocation rides the controller: a revoke or santree turned off while the controller is down, reaches the host with the next set it takes. Confining working directories and writes to the projects root catches client bugs; it is not a boundary |
| Machine's tunnel → box | A Mac's or a Linux machine's own WireGuard client of the box's wg-easy (UDP 51820, the forwarded port), ended inside the agent's service (boringtun + smoltcp, no utun): AllowedIPs the box's LAN address alone, and the agent dials only the link's and the session host's ports through it | WireGuard's keys; the machine makes the key pair, sends the public half over its approved link and keeps the private one, 0600 and the service's; the client is recorded on the machine's grant before it is made. **A stolen tunnel key is a LAN presence at the box's address**, so the client carries a per-client firewall (wg-easy's, on with `firewallEnabled`) of those two ports alone. wg-easy filters in its container's FORWARD chain, so that covers everything one hop on, traefik's 80/443 included; only what the container itself serves (the wg-easy UI at the tunnel's own address) stays reachable, as for every peer. Past the tunnel the node key still gates the controller and the session host. Revoke and log-out delete the client |
| Phone → engine (joining) | `POST /api/device/pair/{ask,claim,pickup,challenge,redeem}`, outside the sign-in, private HTTPS | A one-use ticket, 256 bits, in the controller's memory by digest, five minutes, one per owner session and sixteen in all, sixty requests a minute from one address. The box proves the key the QR code named before the secret leaves the phone; the phone proves its own key; the owner compares six digits made from both keys and a nonce drawn after the claim, and approves the full key with their password. Whoever photographs the code can claim it first, but then the phone in the owner's hand is refused and shows no digits. Before the approval nothing is stored and nothing is provisioned; the invitation is handed only to the approved key, and the owner's session and the person's role are checked again at the redeem |
| Phone → engine (`/api/v1`) | The native app's reads and writes, through its tunnel, at traefik's 443 | A per-device bearer token (`ddevice_…`; `dnode_…` for a phone from before 2026-12-22), matched against a stored SHA-256 digest in constant time before any work, good only while its node is `approved`, replaced by a new pairing and deleted by revoke, forget and the node's own leave. Writes additionally pass `assertMachineActor`'s node-token door and are recorded as `node:<name>`; each runs the button's own flow, ceremonies included. A `ddevice_` token carries a level under its person's role: "look" is the reads, "act" is every operation; an operation added later follows it. A `dnode_` token has no level: it does all of it |
| Desktop app → engine | The app on a joined or unjoined computer (`agent/app/`): the same screens the browser has, bundled in it, asking for actions by name at `/operations` | It joins as a phone does and is a device like one: a `ddevice_` token under its person's role and its own level, decided by the controller on every call. The machine's key opens no screen: it says which computer, never which person. The page holds no token and has five commands, open to the bundled page alone; Rust checks the action's name against the declarations and adds the token. The token is a file only that user reads (Windows: sealed with DPAPI), so a program running as them can take it, as it could a browser's cookie; revoking the device ends it |
| Phone's tunnel → box | A wg-easy client ended inside the app: AllowedIPs the box's LAN address alone, a per-client firewall of the controller's link port and traefik's 443 | As a Mac's tunnel, without the session host's port. Traefik's 443 is every hostname the box serves on the LAN, each behind its own sign-in — what any LAN client reaches. The private key exists in the QR code and in wg-easy. Revoke, forget and leave delete the client |
| A Mac's user → its root service | Daedalus Agent.app, which launchd runs as root from `/Library/Application Support/daedalus-agent/` — a folder chain only root can write — never from the user's copy in `/Applications`, where any admin can rename entries | Install and update are one path: a copy (the app's own, or the release's) into a staging folder root alone can reach, made root's and link-free there, checked — its identifier, its version, its service answering with that version — and only then exchanged into place in one rename; nothing is chowned where a user could still change it. The updater also requires Apple's Developer ID signature of the team with the fixed identifiers. The app's first open installs behind one administrator prompt that names the account it serves, which must be the console user's; a recorded operator changes only with `--replace-operator` |
| Engine → wg-easy | The API on an `--internal` bridge of the two containers, never through traefik | HTTP Basic as wg-easy's one password account (its INIT admin; the credential rendered from the host's sops file into a file the controller reads). Password auth is on for this; the UI's browser path is still OIDC-first. Not an escalation: the controller already runs as the operator |
| Engine → host | The controller's `root.run`, and the verbs of its table | The rules in [The root helper](#the-root-helper) |
| Controller → root | One request line per connection to the root helper's socket | The socket is the operator's and 0600, outside every container; the helper checks the peer is the operator's uid (root refused), takes only a verb nix listed with selector values from nix's lists, and starts that verb's existing unit — [The root helper](#the-root-helper) |
| Engine → GitHub | An installation token, minted by the host, never the private key | The key is root-only on the host and never reaches the controller; the token carries contents, metadata and actions read, checks and deployments write |
| Host → repository code | A clone and a build | Repository content only ever runs as an unprivileged user inside an egress fence; the registry push credential exists for the duration of the one publishing call and is deleted after it |
| Build step → the box | Nothing by design | Rootless BuildKit in its own subuid range; a step that escapes lands as a user that owns nothing of the operator's |

The residual risks, stated rather than hidden: a build step that escapes its
sandbox lands as the BuildKit daemon's user, which can push images for any app;
a repository's own toolchain cache persists between its builds and could carry
files forward; the operator's browser session is as privileged as the operator;
and a leaked MCP write token is as privileged as the UI until it is revoked,
which is why it is LAN-only, labelled, stamped on every use, and revocable from
Settings in one click. A phone's node token is the same grant, and useless
without its tunnel's key beside it: a lost phone is revoked on Settings ›
Machines, which ends both.

---

## Glossary

Most of this vocabulary is invented here, so it is worth stating plainly.

- **Apply** — the act of turning the store's current state into committed
  files and a rebuilt system. The bar at the top of the UI counts what is
  pending.
- **Root helper** — the one door from the controller to root: it
  asks it, it starts a verb's unit.
- **Verb** — one thing the host knows how to do on the engine's behalf; one
  entry in `fleet.daedalus.rootVerbs`, one unit, one script.
- **Snapshot** — a read-only copy of host state, refreshed by a timer into a
  mount the engine reads. Never a live query.
- **The site directory** — the git directory daedalus writes: `site.json`,
  `apps.json`, `nodes.json`, the `daedalus.json` stamp and the sops vault. The
  one directory the engine owns.
- **Drift** — the store and the committed file disagree; an Apply is owed.
- **Stage** — how much of an app exists once it runs, as three rungs: `off`
  (the container runs, nothing can reach it), `lab` (LAN only, shown as Lab),
  `live` (published through the tunnel, shown as Public).
- **Awaiting its first image** — a new app between its create and its first
  image: its apps.json entry carries `awaitingImage`, nix makes nothing for it,
  and the builder builds it, because the build authorizes an app from the
  committed registry at run time. The order is create (the `register` verb, no
  rebuild) → first build → ONE Apply, which creates the app and starts it
  (`agent/deploy/src/create.rs`).
- **Publish mode** — what a build does with its image: `live` deploys it,
  `candidate` only publishes it ([BUILDS.md](BUILDS.md#publish-modes)).
- **Lane** — which stream of commits a build belongs to. One queued build per
  app per lane.
- **Sweep** — the hourly pass that re-queues a commit whose webhook was lost.
- **The fence** — the firewall chain that confines the build users' egress.
- **Managed in nix** — published by hand in the config rather than exported from
  the store. The control plane is: an Apply that broke its entry would take
  down the UI you would use to undo it.
