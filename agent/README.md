# daedalus-agent

The box's presence on a machine it does not run: a Windows service, a
macOS launchd daemon or a Linux systemd service, with the daedalus
app beside it where there is a desktop. It

- **holds the machine awake** while the box's policy says so — a Windows
  power request (`powercfg /requests`, plus the plan's sleep and hibernate
  timers set to never), a macOS IOKit assertion (`pmset -g assertions`), a
  logind inhibitor on `sleep:idle` in block mode on Linux
  (`systemd-inhibit --list`; block mode refuses a suspend the user asks for
  too, while the policy holds);
- **keeps one connection to the controller**, the box's own agent, and
  talks to nothing else (see "The link to the controller");
- **listens on nothing, loopback included**: the app, the session and the
  verbs reach the service through a local socket that knows who is calling
  (see "The local socket");
- **reports the machine** — hardware, OS, usage, drives and their health,
  temperatures, network, battery, pending OS updates, browsers and
  applications, at the level `telemetry` sets (the header of
  `src/telemetry.rs`, and each OS's collector);
- **reads its providers** — a model server such as Lemonade, on loopback,
  its install read off the install itself — runs the box's two residency
  verbs on them, and installs, updates, starts and stops them (see
  "Providers");
- **follows the box's policy** once an admin approves the machine on
  Settings › Machines — keep awake, Claude remote control and where,
  providers (port, pinned release, power, startup), santree — and its
  commands (check for updates, update a tool with the installer that brought it, restart Claude). The
  last policy is kept in `policy.json`, so a restart starts from it. What
  the box may ask is bounded by the machine's own `allow` (see "What the
  machine accepts");
- **reads the games it has a reader for** (one per integration folder, `src/integrations/`) while they are
  played, and takes a picture of the game's window every five seconds, for the
  box's Gaming pages and their MCP tools — each unless `allow` leaves it
  out, and none with `telemetry = "off"`;
- **runs Claude Code's remote control** the way the box runs its own, as a
  job of the OS that outlives the agent, keeps the roster of Claude
  sessions with its three verbs, and brings back the sessions a restart of
  the server ended (see "Claude outside the agent");
- **is shown by the app**: the box's own screens in a window, this
  computer's page, and a small menu (see "The app");
- **keeps the newest signed `agent-v*` release** ready and installs the one
  the box applies, never an older one, and goes back to the previous binaries when a new one
  does not prove itself (see "How an update happens").

How the agent fits the rest of daedalus — the controller as the app's one
door to the machines and to root, the trust boundaries — is
[ARCHITECTURE.md](../ARCHITECTURE.md). This file is the agent's own
behaviour; each module's header is the reference for its protocol.

## Node and controller

`mode` in config.toml says what the agent is, and `src/core/role.rs` holds
the one table of what runs for each. A **node** — every machine that joins
the network — runs all of the above. The **controller** is the box itself:
NixOS, the same code built with the `controller` feature and configured by nix
(the releases for the Mac and Linux carry it too: "A home without NixOS"). It runs the local socket,
telemetry, the session (inside the service), the control plane's web front, the
listener for the machines' links and the metrics page — and no link of its
own, self-update, keep-awake, app or installer (`install` and `uninstall`
refuse there). A node's build refuses to hold `settings`. The feature builds
on Windows too, where nothing runs it: what only NixOS has is
behind the runner (`src/controller/nixos_runner.rs`), what only Linux or unix
has behind a module that refuses (`none.rs`, `no_*.rs`), always with a typed
"this system cannot ..." and never a pass.

## The computer that keeps the home

`holds` in config.toml names the jobs a computer does for the home: `settings`,
`sign-in`, `database`, `door`, `builds` (`core/src/jobs.rs`). Every other computer is
told where each lives and remembers it (`jobs.json`, `src/node/jobs.rs`). The box
holds all five and is updated by nix (`updates = "nix"`). It is one process as the operator
(`daedalus-agent run` under systemd; `serve` is the same in a terminal),
with

- **the control plane's web front** (`src/service/web/`): the pages, their
  operations, `/mcp` and the Watch's overview on a unix socket. It calls the methods of
  `src/controller/api/mod.rs` in process; every type is `src/api/wire.rs`,
  from which the pages' TypeScript is generated (see "The app's wire
  types");
- **its own identity key** (`identity.key`, 0600, made on first start):
  what every machine pins. `controller.rotate` hands its trust to a new
  one (see "Rotating the controller's key");
- **the listener for the machines' links**, where `[controller] listen`
  names an address, and the registry of machines the API's `nodes.*` read
  (`src/controller/link/`);
- **the session host's two files**, where `[controller.session_host]`
  names them: the allow-list it writes from the app's decisions and the
  status file it reads every 2 s (`src/controller/session_host.rs`);
- **the relay to the root helper**, where `[controller] root_socket` names
  its socket: `root.run`, `root.follow`, each run's lines and
  outcome kept for an hour (`src/controller/root/`; the helper itself and
  its verb table are ARCHITECTURE.md's "The root helper");
- **the metrics page** on `[controller] metrics_listen`, for one reader,
  the box's Prometheus: `GET /healthz` and `GET /nodes/metrics` — every
  connected machine's telemetry, Claude and provider series, and the
  controller's own Claude series labelled as a machine of its own, each
  series carrying `node`, `host`, `machine` and `os` — and 404 for
  everything else (`src/controller/metrics_page.rs`,
  `src/telemetry/metrics.rs`). Nix names the box's LAN address, where the
  Prometheus container's connections arrive through pasta's host alias,
  and keeps the port closed in the firewall;
- **the session inside the process**: Claude remote control as its
  transient user unit, only while `claude_remote_control` is on — with it
  off the agent adopts nothing, and a unit of `claude_unit`'s name running
  anyway is left alone and named in the report. No `claude update`: nix
  puts Claude Code there, from the list of tools.

With no controller above it, nix writes the controller's own policy:

```toml
holds = ["settings", "sign-in", "database", "door", "builds"]
updates = "nix"
telemetry = "minimal"                    # full | minimal | off

[controller]
claude_remote_control = true             # default false: the box never starts a second Claude by surprise
claude_workdir = "/home/op/projects/x"   # absent: the most recent trusted project
claude_unit = "daedalus-claude-rc"       # its user unit; absent: daedalus-claude-rc
root_socket = "/run/daedalus-root/root.sock"  # the root helper; absent: no root.*
listen = "0.0.0.0:7788"                  # the machines' links; absent: no listener
metrics_listen = "192.168.0.2:7787"      # the metrics page; absent: none
advertise = ["box.example.org:7788"]     # what machines should dial, for the app

[controller.session_host]                # absent: no session host
address = "box.example.org:7789"
allow_list = "/srv/state/controller/session-host-allow.json"
status_file = "/srv/state/session-host/status.json"
bin = "/nix/store/…/bin/daedalus-session-host"
config = "/nix/store/…-daedalus-session-host.json"
```

Paths must be absolute and addresses address:port (or host:port for what
machines dial), and a key the table does not know is an error, in every
mode: a typo in what nix writes fails loudly. The header of
`src/core/config.rs` has every key.

What the unit nix writes carries (`nix/stacks/daedalus/controller.nix`):
`Restart=always` (the agent is built with `panic = "abort"`, and the Claude
unit, which outlives it, is re-attached); a `LimitNOFILE` with room for 64
links; the link's port open to the LAN alone, the
metrics page's to none; a `claude_unit` no other unit uses, and
`nix-store` on its PATH (see "The claude a job runs, pinned").

## A home without NixOS

"Start here" (the app's first window, or the local socket's `home.start`) makes a
Mac or a Linux computer keep a home itself: `holds` names all five jobs, the
service starts over, and it is the same controller over the same records as a
server's (`src/controller/home.rs`, which has the table of its folders).

- **The first start** makes the authority and the store itself, root's, from
  wherever a cut-off one got to (`src/controller/first_start.rs` `here`).
- **The pages** are inside the binary (`build.rs` `DAEDALUS_PAGES`) and answer on a
  socket only root opens. They are one more app of this computer's front: at
  `http://daedalus.localhost`, for the person who installed Daedalus.
- **The owner** is whoever opens the window: it alone gets the one-time code
  (`home.door`), and the page asks for a name and a passkey, or a password where
  the browser makes no passkey.
- **The first apps** are those of `src/controller/home/starters.json`, carried
  by the runner of every computer (`src/controller/home/apps.rs`).
- **AI models** answer at one address, as OpenAI does, from whichever computer of
  the home allows it ("Run models", asked on each computer). There is no LiteLLM:
  `src/controller/home/models.rs` knows what each computer has, and
  `src/controller/models.rs` chooses one, as on a server. An app the plan lets
  ask finds it inside its own network, with a key made for it (`src/node/asks.rs`);
  a program of the owner's at `http://models.localhost/v1`. Nobody else is answered.
- **A phone** is met by the home's code and joins over the link, to the address the
  home has on its network (`core/src/joining/link.rs`). It reaches the home on that
  network alone: away from it needs a server's tunnel.

**A server without a domain** has the same first page. Its site says `home.arpa`,
as `init` writes it, and nix tells the controller so (`DAEDALUS_NO_DOMAIN`,
nix/platform/front/no-domain.nix). No browser knows the certificate of its proxy
and no phone finds its name, so its pages and its first apps also have the names
above, `http://<name>.localhost`, on every computer and phone that was let in. A
pick there is a change of its settings, which the controller applies by itself
(`src/service/web/own_home/server.rs`). With a domain none of this is on.

Not here, for now: a second disk for the witness, a domain, copies of the data.
The page says that all of it lives on this one computer.

## The crates

One workspace. `plan/` (`daedalus-plan`) turns the manifests and the site's
choices into a machine's plan, and holds the plan every runner reads; it is
data in and data out, on any OS (nix/lib/manifest/README.md, "The plan").
`init/` (`daedalus-init`) writes a first site from a few answers, on any OS, and
is the command that sets a fresh NixOS up with it (`src/setup.rs`); its test
keeps `example-host/` equal to what it writes.
`core/` (`daedalus-core`) is what a machine needs to
be a node and nothing of one OS's service — keys and configs are bytes in
and bytes out there — and two crates build from it: this agent, which
re-exports each module where its own code names it (`crate::link`,
`crate::identity`, `crate::net`, `crate::ipc`, `node::tunnel`), and the iOS
app's library (`ios/core`), a light node (below).

```
core/src/
  identity.rs        the ed25519 key, its fingerprint and node id; a rotation's statement
  link/              the link's protocol: TLS (tls.rs) over the crate's own crypto provider (crypto.rs),
                     certificates (cert.rs), the messages (wire.rs), and a node's side as far as every
                     node shares it — the hello exchange, and a light node's whole conversation (client.rs)
  tunnel/            the machine's WireGuard tunnel (macOS, Linux, iOS); testbox.rs, a box in the test's process
  who.rs             who belongs: the home's words and its list, both signed
  net.rs             the Dialer: direct, or through the tunnel alone; net/line.rs, the direct line (feature `line`)
  ipc/               the one envelope (rpc.rs), line framing (jsonl.rs), deadlines that do not move (deadline.rs)
app/                 the desktop app, a crate of its own over this one (see "The app")
src/
  lib.rs             the module list, grouped as below
  bin/               daedalus-agent (the service and its verbs)
  service/           agent_main: the instance lock, a role's parts started, the workers,
                     the awake hold (HoldKeeper), an update's probation, the watchdog that starts the app again on Windows
  session.rs         the Claude session: supervises the server, reports to the service (Session, Watcher)
  core/              config.toml, the role table, paths, the persisted state, the machine's facts, the log;
                     shared/ — what the service's threads share, one hub per concern, each its own lock —
                     and status.rs, the status document built from it
  ipc/               doors that know their callers (door.rs), the local socket (local/)
  line.rs            what the two ends of the direct line say about it, and what each keeps
  who.rs             the list as both ends keep it on disk and say it
  node/              a machine's side: the link (link.rs), the line (line.rs), the list it holds (who.rs), leaving and the tunnel (enroll.rs), its file (tunnel/),
                     pairing (pair.rs), the awake hold (power.rs), its settings (settings.rs), providers/, runners/,
                     apps in containers (containers/),
                     santree's door (santree.rs), self-update (update/)
  controller/        the box's side, feature `controller`: api/, the machines' links (link/), their lines (line.rs),
                     who belongs (who.rs), key rotation (rotation.rs), session_host.rs, root/ (relay and helper), metrics_page.rs
  api/               the app↔controller contract both sides share: wire.rs, the version, capabilities
  link/              the keys the service follows and their files; wire.rs, the golden tests of the messages
  tools/             the list of tools here: put in place, found, reported (the rules are in the crate ../tools)
  claude/            Claude Code: the supervisor, the roster, the session verbs, recovery, gcroots
  telemetry/         the machine's document, its parsers, Prometheus text
  jobs/              a Claude job of the OS, as pure command lines; os/*/jobs.rs make the calls
  os/                everything that differs by OS, one module per OS exporting the same names
  identity.rs        the key's file (sealed, private); net.rs, the machine's adapter
  dns.rs, discover.rs, exec.rs, http.rs, private.rs, procfs.rs, time.rs, util.rs
```

## Tools

The home's list says which tool, which version and on which computers. A file
per tool, `tools/files/<id>.json`, says the rest: the maker's address, each
system's build, how it says its version, which installers bring it. Adding a tool
is adding that file.

The agent puts one in place as the person, never as root: it compares the
home's fingerprint with what the maker says at the address in the tool's file,
downloads over https, checks the download, unpacks it, asks it its version, then
switches in one step and keeps the one before. A copy somebody else installed
stays as it is until a person hands it over. On NixOS the agent only looks.

```sh
daedalus-agent tools                      # what is here, and who installed it
daedalus-agent tools pick codex /path     # it is there and was not found
daedalus-agent tools forget codex
```

`DAEDALUS_SMALL_DISK=<a small tmpfs> cargo test -p daedalus-tools` also fills a
real disk.

## Light nodes

A node need not run this agent. The iOS app is a **light node**
(`core/src/link/wire.rs` `NodeKind`): its own key, the same link through
its own tunnel, on it only while the app is open. Its hello says `kind:
"light"` with `os` "ios" or "ipados" (either makes it light), offers
`telemetry.minimal` alone, and carries its model. It pushes `telemetry`
(the same document, the fields a device has, with `battery.low_power`) and
a `status` that repeats its hello's facts; it may `leave`. The controller
(`src/controller/link/registry.rs` `Reg::light`) approves, holds pending
and revokes it like any key, and otherwise asks nothing of it: no policy
in its welcome or after, every command and verb refused `unsupported` and
never queued, no santree grant in the session host's allow-list, nothing
kept but those two documents. On `/nodes/metrics` its
`daedalus_agent_link_alert` is always 0 — being away is ordinary — and it
has no Claude, provider, services or application series; its battery is
`battery_percent`, `battery_charging` and `battery_low_power`.
`nodes.list` names it by `kind`.

What is paired with a light node and is not a node itself rides in its
telemetry: `accessories` (`src/telemetry/model.rs` `Accessory`), today an
Apple Watch (`kind: "watch"`; any other word reads as `unknown`) with
its name, model, watchOS version and build, battery, storage and the time
the watch read them. The key is absent when there is none, so an agent's
document is what it was. The controller keeps the first four of a sample
with each text cut to 256 bytes (`Telemetry::bounded`), answers them in
`nodes.get {full: true}`, and serves two families per accessory on
`/nodes/metrics`, labelled like every series of the machine plus
`accessory` (its name, else its model) and `kind`:
`daedalus_agent_accessory_info{…,model,os_version}` = 1 and
`daedalus_agent_accessory_battery_percent`. Nothing alerts on either.

## The link to the controller

Every machine keeps ONE outbound connection to the controller, and only
the controller talks to the app: a star with the box at the centre. The
link carries control messages — who a machine is, how it is, what it runs,
and the box's word back — never data-plane traffic. The header of
`core/src/link/mod.rs` is the reference (transport, framing, trust, limits);
`src/node/link.rs` is the machine's side, `src/controller/link/` the
controller's.

**Transport.** TLS 1.3 on every OS through rustls, over pure-Rust
primitives the crate plugs in itself (`core/src/link/crypto.rs`), so the link
builds no C crypto library; the tunnel and the direct line bring ring. It goes
over the direct line where one is up (below), else over TCP to the address.
Each end presents a certificate made from its ed25519 identity key;
there is no CA and no hostname. A key is shown as the SHA-256 of its public
key, four hex characters to a group (`3f2a:9c01:…`); a node id is the first
sixteen hex characters of the same digest.

**Where it connects, and whom it trusts.** The address is config.toml's
`settings_address`, else the SRV record `_home-settings._tcp` under
the search domains DHCP handed out (and `search_domains`). The key is
config.toml's `settings_key`, which `install --key` or `pair` writes
and nothing else supplies — nothing is trusted on first use.
A machine without a pin is **unpaired** and dials nobody. A controller that
presents another key is refused, and the status page and the app say
**controller key changed**.

**Enrollment.** A key the box knows nothing about waits PENDING, with no
right: whatever it says but a heartbeat ends the link, and nothing of it is
stored. Once each side has proven its key the box draws 32 random bytes for
that connection and sends them; both sides make the same six digits from the
two keys and those bytes (`core/src/pairing_code.rs`). The machine shows them
in its app, in `status` and at the end of `install` and `pair`; Settings ›
Machines shows them beside it. An owner compares, types their Daedalus
password and approves: one transaction writes the machine and its grant, for
exactly the key shown. The waiting link ends and the machine comes back under
its grant. An agent that sends no digits of its own still waits; the page
then shows both fingerprints. A key that was revoked, or whose grant was
withdrawn, is refused, and so is every key while the box cannot read its
records. Once approved the machine pushes
its status, telemetry, Claude report and roster, and providers document,
each on change and at least every minute; the controller sends the policy
and commands, each acknowledged at once.

**Rotating the controller's key** (`src/controller/rotation.rs`).
`controller.rotate` makes a new key beside the old one and signs, with the
OLD key, the statement that the new one succeeds it. Until the grace period
ends the listener presents each machine the key it pins (the machine names
it in the TLS server name), and every connection under the old key gets the
statement once: the machine checks it against the key its handshake just
proved, re-pins `settings_key` in config.toml in place, and reconnects.
A machine that holds the list (below) follows its words instead of the
statement, over the line too, and whenever it comes back. One without it that
was off all along is re-pinned by hand (`pair --key`). Rotation is no way out
of a stolen key: whoever holds it can sign too. The recovery key is.

**Who belongs** (`core/src/who.rs`, which holds the rules; the home's side is
`src/controller/who.rs`, a computer's `src/node/who.rs`). Every computer keeps
the same signed text in `who.json`, public keys only:

- **the words**: who holds the settings, and the public half of the recovery
  key. Each is signed by the holder before it or by the recovery key;
- **the list**: which keys belong, signed by the holder.

The home signs a new list when what its records let in changes, and
`Registry::may_speak` asks that list. Each computer gets it over its link at
once, or when it is back, and refuses an older one. The home notes who holds
which: Computers says who has not heard of a removal, since when, and which
computer has no list yet (an agent from before it).

**One recovery key.** It lets an owner back in, and it names who holds the
settings. Two values are derived from it: a digest in the store, and a signing
key whose public half stands in the words. The key itself is shown once and
kept nowhere. It is offered on Computers when the first computer has joined,
and nothing waits for it. An owner who has one from before types it once, or
makes a new one. Where two computers both hold the settings, the recovery key's
word wins; the other signs nothing more and says so on Computers.

**Joining by a code** (`src/meeting/`, `src/controller/meeting.rs`), where the
home has a meeting server (`nix/modules/meeting`; its address is
`names/names.json`'s `meeting`). The home shows one code, typed or scanned, for
ten minutes: asked for by an owner on Computers › Add and manage, or by `code`
on any approved machine. The other side gives it to `join CODE`, the app or the
phone. The two meet at the server, each shows the other's name, and both people
say it is theirs. That yes is the approval: an owner said it, the home knows
the key it met, and the machine pins the key it met, so there are no digits. It
is approved as any other is and allows nothing until its owner says so. What a
machine publishes about where it is carries a number kept on its disk that only
rises (`src/meeting/number.rs`).

**Files that hold trust.** `identity.key`, `config.toml` and `policy.json`
are read only when their owner is trusted (SYSTEM or Administrators on
Windows, root or the agent's own user elsewhere), and `install` refuses a
data directory or config someone else made. Every file the agent writes is
written whole or not at all, never through a planted link
(`util::write_atomic`). The key is its owner's alone — 0600 on unix, a
protected DACL on Windows — set as it is created.

## The direct line

One line between a computer and its home for everything the two say to each
other, over iroh (`core/src/net/line.rs`, the only file that knows it): straight
from one to the other where their networks allow it, else through the home's
relay, which cannot read it. Its maker's servers are never used.

**What goes over it.** The link, whole: its own TLS, keys and grants, so a line
gives no right that the link does not. And santree's pipe to the session host.
Updates never do: they come from the release feed.

**When it is on.** The home (`src/controller/line.rs`) looks for the meeting
server of `names/names.json` once a minute. The first answer turns its line on
for good: after that a computer on the same network needs no server. Each
approved computer asks over its link (`line`) and is told the home's signed
address, its relay and a pass; it keeps them in `line.json`, so its next start
calls by the line first, from anywhere. `[controller] line = false` in the
home's `config.toml` keeps it off, and computers forget it when they next ask.

**In which order** (`src/node/line.rs`). Direct, then the relay, then the way
without a line: the address, or the tunnel. On that last way the computer calls
again in the background, after 5 seconds and up to a minute apart, and the link
moves over when the line is up. An agent or a home from before the line goes on
as it was.

**The pass to the relay** runs a week and is new every day. iroh shows a relay
the pass it started with for as long as it runs, so an end with a newer pass
starts its line again: a computer before its next call, the home only when the
relay turned it away. A computer that is out of reach of its home for a week,
tunnel included, shows its old pass: for half a year that gets it one minute at
the relay, enough to ask its home for a new one, if its home still knows it.

**Who may speak.** `Registry::may_speak` alone, asked before the home reads
anything a caller says and twice a second while its line is open. A computer
taken out of the home is off within a second.

**Off and back.** Each side says every 3 seconds that it is there. One that
sleeps or loses its power is known to be off after about 10, and calls by itself
when it is back. The computer's page says how its link goes: directly, through
the relay, or to the address.

A phone has no line: its library is built without it. `src/controller/line/tests.rs`
runs a home and its computers as processes with a relay that misbehaves;
`e2e-meet.sh` puts two computers behind real routers.

## A tunnel, away from home

A Mac or a Linux machine under its own approval may ask the box for a
WireGuard tunnel of its own: `daedalus-agent tunnel`, or "Reach the box away
from home…" in the app (`src/node/enroll.rs`). The machine makes the
WireGuard key pair and sends the public half over its approved link; the box
makes the client (an ordinary one of its wg-easy) and answers with the
address, the endpoint and the preshared key. The service checks the whole
answer, keeps it in `tunnel.toml` (its own, 0600) with the private key,
which never leaves the machine, and links through the tunnel from then on, at
home or away. The box makes at most one a minute for a machine, records it on
the machine's grant before it makes it, and takes it away with the grant. A
machine kept from before the grants, one that waits and a Windows machine get
none.

**Leaving.** "Log out of the box…" tells the controller, which ends the
grant and deletes the client, and forgets the box here: pin and address out
of config.toml, the tunnel down, `tunnel.toml` and the kept policy deleted. A
machine the box revokes loses its tunnel with its grant. On a Mac, Remote
Control stays off after leaving and before the first policy. At startup the
app asks the service for the effective policy, including local restrictions.
If the service is unavailable, the app waits with Remote Control off. It
reports any existing unmanaged Claude job without stopping it.

**The tunnel** (`core/src/tunnel/`) runs in the service: boringtun and
smoltcp on one thread — no utun device, no route — reaching one address,
the box's, and dialling nothing else. Linux builds the same code, so its
tests and `e2e-tunnel.sh` (against a real wg-easy) run there; Windows
builds none of it.

## The local socket

The app, the session and the verbs (`daedalus-agent status`, `claude
restart`) reach the service through one local socket (`src/ipc/local/`;
its header has the methods): `run/agent.sock` in the data directory on
macOS and Linux, 0666 in a 0711 directory with the kernel's word on the
peer as the gate; the named pipe `\\.\pipe\daedalus-agent` on Windows,
whose DACL lets nobody create a second instance. It serves root (SYSTEM),
the service's own user, and the users the machine runs Claude for — on
Linux the session user `install` recorded, on macOS the console user, on
Windows every logged-on user — and the client checks the other end is the
service, so a socket squatted while the service is down cannot give the
session orders. One request per connection, within a deadline on both ends
(`src/ipc/door.rs`). The socket carries a meeting by a code for
root and the user who installed the agent; trusting the home it met is an
administrator's, as `pair` is.

**santree's socket** (`src/node/santree.rs`, macOS and Linux):
`run/santree.sock` beside it, served to root and the user who installed the
agent only — a connection there is a shell as the operator on the box. For
each connection the agent opens TLS 1.3 to the box's session host
(`session-host/`), proving this machine's key and pinning the host's from
its policy, and pipes the bytes without reading them; its first line says
`ok`, or why not (`santree_off`, `host_key_changed`, `unavailable`).

## The app

`app/` is one Tauri 2 program (`daedalus-agent-tray`, the name every
installed agent updates it by): a window holding the box's own React
screens, bundled inside it, and a small menu. The service is another
process and runs without it; closing the window hides it, and quitting the
app stops no service.

**What it shows** follows two questions. Is this computer joined? If not,
the window says Join. Does the box answer? If it does, the window is the
box's screens; if not, it is **This computer**: the connection, the tunnel,
Claude, the jobs, the games, the models, the logs, and the switches, read
from the service once a second. It needs no network. The window goes there
by itself when the box has not answered for half a minute, and back when it
does.

**Who it is.** The app is a device, paired as a phone is: a link from the
box, an owner's approval, a level ("Can look", "Can look and act") the box
enforces on every call. The machine's own key says which computer this is
and never which person, so it opens no screen. The app's token is kept in
the user's own files (Windows: sealed with DPAPI) and never reaches the
page.

**What the page can do.** Its commands (`app/src/main.rs`): `bootstrap`,
`act` (an action by its declared name, checked in Rust against the
declarations), `computer`, `ask_computer` (a fixed list), `join`, `code` (the
home's code, to show) and `report`. There
is no general fetch, and only the bundled page may call them
(`app/capabilities/main.json`). An action this box does not have yet says to
update the box.

**The switches** — Keep awake, Claude Remote Control, santree on the box —
are the machine's own settings and the box decides them
(`src/node/settings.rs`): a click asks the service, which sends the link's
`policy_request`; the switch shows the value on its way until the box's
policy carries it, and why when it does not within 30 seconds. santree ON
is never sent: it opens the page in Daedalus where an admin confirms it.
Only the user who installed the agent (or root) may change them; on Windows
every user at the desktop may change the two there.

**The session.** On Windows and macOS the app runs it, in the user's
desktop session with the user's Claude login; on Linux the session is a
user unit of its own and the app only shows it. Linux needs GTK 3 and
WebKitGTK 4.1 (x86_64 desktops), and `libayatana-appindicator3` for the
icon; without the icon the window is the way in.

To build it: `node controller-web/build.mjs` first (the pages land in
`ui/dist/controller`), then `cargo build -p daedalus-app`. A debug build
without the pages works and says so; a release refuses.

## Install

From an administrator PowerShell on Windows:

```powershell
Set-ExecutionPolicy -Scope Process Bypass -Force
irm https://daedalus.toscanini.me/install.ps1 | iex
```

[`install.ps1`](install.ps1) puts the release in `C:\Program
Files\daedalus-agent\` and runs `daedalus-agent install`, which refuses
any other directory, or one anyone but SYSTEM, Administrators or
TrustedInstaller may write; registers the service (LocalSystem, automatic,
restart on failure) and the app under the Run key; writes `config.toml`
if there is none; and starts the service. It gives the data directory a
protected DACL (Users may read the kept policy; the key, config.toml,
`agent.lock` and the service's logs are SYSTEM's and Administrators'
alone). Nothing opens in the firewall.

On a Mac (macOS 13 or newer), as the user whose Claude Code should run
there: download the disk image (the website's "Download for Mac", or the
newest release's `daedalus-agent-macos.dmg`), drag **Daedalus Agent** into
Applications and open it. One administrator prompt says what it installs
and for whom; then "Pair with the box…" joins the box. The install line of
Settings › Machines does the same from a terminal, pairing included. Its `install` copies the bundle
into a staging folder only root can reach, makes it root's, checks its
identifier, its version and that its service answers with that version,
and only then exchanges it into `/Library/Application Support/daedalus-agent/`,
which launchd runs from: the service as a LaunchDaemon, the app
as a LaunchAgent, both under the app's name in System Settings › Login
Items. It records the user it serves (`installer.json`), which a later
install changes only with `--replace-operator`. Taking it off
again is the same on every system (below).

The same app comes from Homebrew, as a cask in the tap
[santiagotoscanini/tap](https://github.com/santiagotoscanini/homebrew-tap),
which follows the newest stable `agent-v*` release by itself; open it once
from Applications afterwards, as above:

```sh
brew install --cask santiagotoscanini/tap/daedalus-agent
```

On Linux, or a Mac with nobody at it, from a terminal, as the user whose
Claude Code should run there:

```sh
curl -fsSL https://daedalus.toscanini.me/install.sh | sudo sh
```

[`install.sh`](install.sh) checks every file against the release's signed
manifest where the machine's openssl can (OpenSSL 3), else trusts HTTPS to
GitHub. On a Mac it runs the bundle's own `install`, as opening the app
does. On Linux (systemd 240 or newer; x86_64 or aarch64; NixOS is
configured through nix instead) it puts the static service in
`/opt/daedalus-agent/bin` (the app beside it on x86_64), and `install`
writes the service's unit (root, `Restart=always`), the session's user
unit — enabled for the user who ran `sudo`, with lingering on, so Claude
runs with nobody logged in — and the app's XDG autostart entry.
Taking Daedalus off a computer is `daedalus-agent uninstall`, or "Leave" in the
app's own settings. It works with no service running. Without a choice it only
says what would go, how big it is and where; `keep-data` leaves what the apps
keep and, on a home, the home's own data, which a later install finds again;
`everything` leaves nothing. What goes is one list for each system
(`src/remove/list.rs`), and a test fails when the code makes something that is
not on it (`src/remove/made.rs`). What a person put in a folder of ours, or
picked for an app, is never touched. Tools it brought go; a copy that was there
before and was handed to it comes back. Cut short, it goes on to the end when it
is asked again. `nix build .#vmtest-remove` compares a whole clean Debian before
and after; `macos/before-after.sh` and `before-after.ps1` do it by hand on a
Mac and on Windows.

Re-running either script replaces the binaries and keeps the config,
except the two keys `--at` and `--key` (`-At`, `-Key`)
set. Neither installs a release older than `MIN_VERSION`.

### Pairing

A machine installed without a pin is unpaired: the service, session and app run, but it dials nobody
(`src/node/pair.rs`). Where the home has a meeting server, `join CODE` or the
app's Join takes the code it shows (Joining by a code, above). Three ways without
one, each with the key Settings › Machines shows:

- **The installer asks** at its end, where it has a terminal.
- **`daedalus-agent pair --key KEY [--at HOST:PORT]`**, as root or
  an administrator: config.toml written through `install`'s own writer, and
  the running service told to read it again (`link.reload`); the link
  starts over under the new keys at once. `pair --check` exits 0 when
  paired.
- **The app's Join**, while unpaired: it checks the
  pasted key (or a whole pair or install line), then runs `pair`
  **elevated**, behind the OS's own prompt — UAC, the administrator
  password, polkit's `pkexec` (`app/src/elevate.rs`). Pairing asks what
  `install` asks because the controller a machine trusts commands its
  service.

Each ends the same way: the machine shows six digits and waits for an owner
to compare and approve them (Enrollment, above).

## Claude outside the agent

Claude remote control and every session the agent resumed run as **jobs of
the OS**, never as the agent's children: the session starts each, watches
it, stops it, and after any restart of its own finds it running by its
name and re-attaches. So updating or restarting the agent never ends a
Claude session. Each job appends to a log of its own (`claude-rc.log`,
`claude-session-<uuid>.log`), rotated in place past 20 MiB. `src/jobs/` has
the pure command lines, `src/os/*/jobs.rs` the calls.

- **Linux and the controller**: a transient systemd user unit
  (`daedalus-claude-rc.service`, `claude-session-<uuid>.service`), stopped
  whole with its cgroup.
- **macOS**: a launchd job in the user's `gui/<uid>` domain, its plist in
  the session's own state directory (never `~/Library/LaunchAgents`), with
  no `KeepAlive` — the supervisor decides what runs again.
- **Windows**: a process detached from the app, recorded by pid AND
  creation time so a new app never adopts a later process with the same
  pid. A resumed session's terminal is a ConPTY owned by this binary's
  **holder mode** (`claude-holder`, `src/os/windows/holder.rs`), run from a
  per-version copy so a long session never blocks an update.

A resumed session needs a terminal on every OS (with pipes the CLI falls
back to `--print` and exits): util-linux's or BSD `script`, or the holder.

### Automatic session recovery

A restart of the server ends every session it spawned, and those cannot be
picked up from claude.ai. So the session keeps the set of open sessions
(`claude-recovery.json`) and, after any start of the server it performs —
the restart verb, a new directory, the server dying, a reboot — and once
the server has registered again, resumes each that is not running, through
the ordinary resume verb with all its checks, newest first, at most 16.
Each attempt is a row of the roster's `actions`, and the report's
`recovered` holds the last run. A session the operator stopped is not
brought back (`src/claude/recovery.rs`).

### The claude a job runs, pinned

Where the `claude` a job runs is a nix store path (the box), the session
keeps it from the garbage collector while the job runs: a `gcroots/<job>`
link in its state directory, registered as an indirect root with
`nix-store --add-root` — something the operator's own user may do — and
removed once the job is gone (`src/claude/gcroot.rs`).

### The roster and the verbs

The session keeps a **roster** of every Claude Code session on the machine
(`src/claude/roster/`): the CLI's own `claude agents`, the transcripts
under `~/.claude/projects` (titles, counts and the last prompt, credential
shapes redacted — `src/claude/redact.rs`), the sessions it resumed, their
CPU and memory where the OS accounts for them, and the last 24 verb
outcomes; bounded to 512 KiB. It runs **three verbs** on one session
(`src/claude/sessions/`), each taking a selector and nothing else:
`resume <uuid>` (in the trusted project directory that holds its
transcript, refused when anything already runs it), `stop` (a session it
resumed, or a background agent) and `remove` (a background agent's
record). Every verb is refused while the policy keeps Claude off. A
development run with `DAEDALUS_AGENT_DATA_DIR` names its jobs apart, so it
never touches an installed agent's.

## Providers

`src/node/providers/` reads a model server on loopback every minute and
pushes the `providers` document up the link. Lemonade is the one kind.

- **Found by its install**, never by the app inventory
  (`os::lemonade::find`): on Windows the MSI's `Software\AMD\Lemonade
  Server` key in the console user's hive (per-user, the MSI's default) or
  HKLM (per-machine), and `LemonadeServer.exe`'s process, session and
  account; on macOS the pkg receipt and the `ai.lemonadeserver.server`
  LaunchDaemon; on Linux the package that owns `lemond.service`. The
  version is `/health`'s, never the installer's. A catalog that cannot be
  read is reported unknown (`models: null`), never empty.
- **`provider_install`** installs or updates to one release: only from
  `github.com/lemonade-sdk/lemonade/releases/download/<tag>/`, kept only at
  the size and SHA-256 the box sent, and refused while the policy pins
  another, while nobody is logged on (Windows), for another user's per-user
  install, or over a server no installer registered. A journal in
  `providers/lemonade-install.json` holds each step before it runs —
  download, graceful stop, silent install, `/health` at the target,
  `/internal/set` wiring (every address, the port, no broadcast, the
  origins the box names — kept on every read after, so a restart or a new
  origin is wired within a minute), the wanted power state — so a reboot resumes it; a failure reinstalls the
  installer the last good install kept (Windows uninstalls first: the MSI
  blocks a downgrade). Catalog ids gone after it are reported (`vanished`)
  with the installer log's tail. On Windows msiexec runs in the console
  user's session with their token, so the MSI's relaunch runs as them; a
  per-machine install runs as SYSTEM, and the server it relaunches outside
  the session is moved into it.
- **`provider_power`** starts or stops it — Windows: `LemonadeServer.exe
  --silent` in the user's session, `/internal/shutdown`; macOS: launchctl
  on the label; Linux: systemctl. The operator's word stands until the
  policy's `wanted` moves. A server seen running and then gone without the
  box asking (the app's Quit) stays off until the next logon or an
  operator start (`manual_off`, kept across agent restarts, not reboots).
- **`always_on`** keeps the OS's own startup switch: Explorer's
  `StartupApproved\StartupFolder` value for the Startup shortcut, launchd's
  enable/disable, systemd's.

One verb runs at a time; each outcome is a row of the document's
`actions` under the controller's request id.

## GitHub runners

`src/node/runners/` runs GitHub's own Actions runner for the box, one job
per run. macOS only (`os::runner`; the other systems refuse and do not offer
the `runners` capability). Nothing of the runner ships in the agent.

- **The release** is the policy's `runners.pin`: one archive of
  `github.com/actions/runner/releases/download/<tag>/`, kept in
  `<data>/runners/cache/` only at the size and SHA-256 the box sent, fetched
  when the pin moves. GitHub stops giving jobs to a runner release about two
  months old, so the box moves the pin.
- **`runner_start`** takes a name and the just-in-time config the box got
  from GitHub for it. The archive is unpacked afresh into
  `~/.daedalus-runners/<name>/` and started as a launchd job in the
  operator's session (`gui/<uid>`), as the operator: a job has their home,
  their keychain and their Xcode, which is what signing a build needs, and
  is why only one's own private repositories belong here. The config is a
  credential for that one runner: it reaches the runner through its
  environment, read from a 0600 file removed in the same command, and is
  never in an argument, a plist or a log. Refused with the reason while the
  policy is off, the release is not held, nobody is logged in at the
  console, or `parallel` runs are going.
- **A run ends** when the runner exits (it takes one job and deregisters
  itself) or on `runner_stop`; its directory is removed either way. The
  tool cache (`_tool/`) and a week of the runner's own output (`_logs/`)
  stay. A run survives an agent restart: `<data>/runners/active.json` names
  what was started.
- **The `runners` document** carries the switch, the slots, why none can
  start (`blocked`), the release held, and the running and last eight runs
  with the runner's own last lines. A run going also says its repository
  (the box names it in `runner_start`), the job it took (the runner prints
  `Running job:`), the step it is on (the end of the worker's log in
  `_diag/`), and what its process tree uses: processor as a percentage of
  one core and resident memory, measured every ten seconds. A job's output
  is GitHub's and never passes through here.
- **The menu bar** shows the same under **Runners** on a Mac: whether one
  can start, then two rows per run going (repository and job; step, time,
  processor and memory) and the last one that ended. It reads the status
  document's `runners`.

## Apps in containers

`src/node/containers/` carries a machine's plan (`plan/src/document.rs`, what the
box's own NixOS is built from) out in rootless podman, on a Linux machine
with no Nix and on a Mac. Its header is the reference; Debian 12 and 13 and Fedora are
what it was tried on.

- **Off until said at the machine**: *Run apps* in its app, or
  `daedalus-agent allow on apps` (`containers on` is the same switch). Nothing on the link can turn it on, and
  another controller, a log-out or a revocation turns it off. Off removes
  everything it made but the apps' folders and secrets.
- **Podman is not installed for you.** *Run apps* says what is missing, with
  the command that installs it.
- **Added only where there is room.** Before anything is pulled, a new or
  changed app is held against the memory it says it needs (its parts'
  `memoryMb`) and the disk its images take, which their registry says. The
  disk is asked again before it starts.
- **Refused before anything is pulled**, by field: what a plan asks that this
  cannot do (a header that says who signed in, an isolated address, a
  database, mail, another app to wait for), a person's folder nobody has
  placed here, an image with no digest. A plan has no field for a privilege, a
  device or the host's network.
- **A plan names folders, never where they are.** `/var/lib/daedalus-apps` is
  this machine's Daedalus folder: `apps/<app>/<folder>` for what an app keeps,
  `cache/<app>/<folder>` for what it makes again. A folder on another disk, or
  a person's own, is recorded here by root: `containers place APP FOLDER PATH`.
  Such a folder is never made, handed over or removed.
- **An app waits for its disk.** The place is recorded with the ID of the disk
  it is on. While another disk or none is there, the app is stopped, its
  `waiting` says which folder it waits for, and the other apps run. It starts
  by itself within seconds of the disk's return.
- **An apply is a difference**: a run whose revision is the same is not
  touched. One that does not start puts back what ran, as does an agent
  killed on the way, at its next start. `undo` goes back one plan.
- **An app may have several parts**, on a network of its own. They start in the
  order `dependsOn` says, each once the ones before it are ready, and one that
  dies comes back alone. A part that is not ready within three minutes fails an
  apply; after a boot only its own app waits for it, and `waiting` says so.
- **Every container gets** a small init process (podman's `catatonit`; without
  that package it runs without one, and the log says so), no new rights, the
  home's time zone, 1 GB of shared memory at most and 30 seconds to stop, or the
  app's own `stopSeconds`.
- **An app has no port of its own on the computer.** It is opened through the
  agent's front ([below](#opening-an-app)) and in no other way.
- **An app runs a tested version**, by its fingerprint. `nix/tested/images.json`
  is what a server has proven, and this agent carries the list it was built
  with. The page of an app says its version and offers a newer one of the list;
  one press (`containers update APP`) moves to it, and one that does not start
  puts back the one before. An image the list does not know is left alone. One
  with no build for this processor is refused before anything is downloaded.
- **On a Mac** podman is in one small Linux the agent brings, updates and removes
  by itself ([macos/linux/README.md](macos/linux/README.md)); all of the above
  holds there. Apple silicon and macOS 26. "Start here" switches
  apps on with the rest of the home; elsewhere `containers on` does.
- `containers remove` (Mac) removes what the apps kept too.
- **Root gives it a plan** with `containers check` and `containers apply`, or the
  home sends an app ([below](#an-app-the-home-put-here)).

## An app the home put here

A person picks a computer on an app's page and it runs there ("Run Memos on
studio"). `src/orders.rs` is what the two say, `src/controller/placed.rs` the
home's end and `src/node/orders.rs` the computer's.

- **An order is a difference**: the apps to run, to stop, or to delete with what
  they kept. An app the home does not know of is never touched. It is signed for
  one computer by the key that holds the settings, and it has a number: an older
  one, one said again, or one of another home changes nothing.
- **The choice is kept at the home** (`placed.json`, for root and the home alone)
  before it is said, and at the computer before it is carried out. It waits while the
  computer is away, it is done once, and the home asks again until it has the
  answer.
- **The computer has the last word.** Its owner lets it run apps or it refuses,
  and what a plan cannot have there is refused before anything is pulled, in the
  same words the page shows. A refused first start leaves nothing.
  What a person removes at the computer itself stays away, and the home hears of
  it (`Orders::left`).
- **What a person enters** goes with the order to that computer alone and is not
  kept at the home. A secret Daedalus makes is made where the app runs.
- **An app has one home.** With data at the server or on another computer it
  stays there: nothing moves data yet.
- **Which apps can** is read from their own files (`src/controller/placing.rs`):
  the plan is made for that computer, and what stands in its way is said in words.
  `private: true` in `module.json` keeps an app to the computers of the person
  who puts it there.
- The computer speaks first on that talk, so an agent from before this hears
  nothing and is marked as sent nothing. A home from before this never opens it.

## Opening an app

`src/node/front/` carries a visit to an app and checks the person first. Its
header is the reference.

- **`http://photos.localhost`**, on the computer that has the app and on every
  other computer of the home, at home and away. Two computers with an app of one
  name have `photos--laptop.localhost` too. A phone opens it inside Daedalus.
- **Only my devices.** One function, `decide.rs`, lets a visit in. It is asked
  where the visit comes in and again where the app is. On the computer itself,
  the system says which user holds the other end of the connection. Another
  website in the same browser may link to an app, and nothing more.
- **Nothing in the address after the name**: the agent, already the system's
  service, listens on port 80 of 127.0.0.1 and ::1 while there is an app to
  open. If another program has it, 8480 or the next free one is in the address
  until port 80 is free, and the page of the computer says so. On a Mac the names
  are also written in `/etc/hosts` for Safari, and taken out with the last app.
- **Another computer's app** passes through the home, which has the direct line
  to both (`src/controller/visits.rs`). A computer that sleeps is a page that
  says so within a second.
- **Also on my home network** is a switch of each app, off until someone says
  yes at that computer (`containers network APP on`). That app has a
  port of its own there, from 8501, open to anyone on the network.

## Verbs

```
daedalus-agent install [--at HOST:PORT] [--key FINGERPRINT]
                                    register and start the service, the session and the app (administrator / sudo);
                                    without --key the machine runs unpaired. macOS: from inside Daedalus Agent.app;
                                    --installer-uid UID, --replace-operator
daedalus-agent pair --key FINGERPRINT [--at HOST:PORT]
                                    trust that controller key (administrator / sudo); pair --check
daedalus-agent join CODE            join the home that shows this code (administrator / sudo)
daedalus-agent code                 show the home's code, for another computer or a phone to join by
daedalus-agent tunnel               (macOS, Linux) once approved: a tunnel of its own to the box
daedalus-agent uninstall            say what would go and what would stay
daedalus-agent uninstall keep-data|everything --sure
                                    take Daedalus off this computer (administrator / sudo)
daedalus-agent run                  the service's entry point (the SCM, launchd, systemd — and nix for the controller)
daedalus-agent serve                the same in the foreground, in a terminal
daedalus-agent session              the Claude session without the app: the Linux user unit
daedalus-agent status               the running agent's status document, through the local socket
daedalus-agent update [--apply]     check the release feed now; --apply installs, with the service stopped
daedalus-agent allow [on NAME | off NAME]
                                    what the server may use this machine for; without words, the list
daedalus-agent containers on|off|status
                                    (Linux, macOS) whether this machine runs apps for the box, and which run
daedalus-agent containers check FILE | apply FILE | undo
                                    (Linux, macOS, root) a machine's plan: could it run, run it, go back
daedalus-agent containers update APP
                                    (Linux, macOS) an app on its newer tested version, or back if it does not start
daedalus-agent containers place APP FOLDER [PATH]
                                    (Linux, macOS, root) where a folder of an app is kept, and on which disk;
                                    without PATH, with Daedalus again. Nothing is moved
daedalus-agent containers remove    (macOS, root) every app and all it kept gone from this Mac
daedalus-agent inside               (the small Linux of a Mac) podman for the Mac's agent
daedalus-agent claude restart       ask the session to restart `claude remote-control`
daedalus-agent claude-holder "…"    (Windows) a resumed session's pseudo-console; the app starts it
daedalus-agent root-helper --table FILE
                                    (the box) one connection to the root helper; its socket unit starts it
daedalus-agent outcome done|refused WORDS
                                    (the box) a root verb's unit says how its run ended
daedalus-agent version
```

An unknown verb prints the list and exits 2.

## On the machine

Windows:

```
C:\Program Files\daedalus-agent\daedalus-agent.exe        the service (.old / .new around an update, .bad after a rollback)
C:\Program Files\daedalus-agent\daedalus-agent-tray.exe   the app, started at logon
C:\ProgramData\daedalus-agent\config.toml                 local knobs, never policy; edit and restart
C:\ProgramData\daedalus-agent\state.json                  the last update check and install, an update on probation, a version rolled back from
C:\ProgramData\daedalus-agent\identity.key                the machine's key
C:\ProgramData\daedalus-agent\policy.json                 the last policy the controller sent
C:\ProgramData\daedalus-agent\agent.lock                  held while the service runs: one per data directory
C:\ProgramData\daedalus-agent\providers\              a provider install's journal, its installers (the last good one kept), the user's manual-off
C:\ProgramData\daedalus-agent\logs\agent.log.*            the service's daily log
\\.\pipe\daedalus-agent                                   the local socket
%LOCALAPPDATA%\daedalus-agent\logs\                       the app's and the session's logs, claude-rc.log, claude-session-<uuid>.log
%LOCALAPPDATA%\daedalus-agent\{jobs\,claude-recovery.json} each Claude job's record; the sessions to resume
```

macOS:

```
/Library/Application Support/daedalus-agent/Daedalus Agent.app   what launchd runs (root's): the service, linked from /usr/local/bin, and the app
/Library/Application Support/daedalus-agent/.update/             root's alone: stage/, old/ (until the new one proves itself), bad/
/Library/Application Support/daedalus-agent/{config.toml,state.json,identity.key,policy.json,installer.json,agent.lock,logs/}
/Library/Application Support/daedalus-agent/tunnel.toml          its WireGuard config (root's, 0600); absent: no tunnel
/Library/Application Support/daedalus-agent/run/{agent,santree}.sock
/Library/Application Support/daedalus-agent/containers/          apps in containers: the switch (on), state.json, secrets/
/Library/Application Support/daedalus-agent/linux/               the small Linux: images/, machine.json, own/ (the operator's: data.img is what the apps have)
/Library/LaunchDaemons/me.toscanini.daedalus-agent.plist         the service's job
/Library/LaunchAgents/me.toscanini.daedalus-agent-tray.plist     the app's job
/Applications/Daedalus Agent.app                                 the user's copy: opening it shows the window, or installs; the app keeps it at the installed version
~/Library/Logs/daedalus-agent/                                   the app's and Claude's logs
~/Library/Application Support/daedalus-agent/{jobs/,claude-recovery.json}
```

Linux:

```
/opt/daedalus-agent/bin/daedalus-agent{,-tray}        the service (.old / .new / .bad as above) and, on x86_64, the app
/var/lib/daedalus-agent/{config.toml,state.json,identity.key,policy.json,session.json,agent.lock,logs/}
/var/lib/daedalus-agent/run/{agent,santree}.sock
/var/lib/daedalus-agent/containers/                   apps in containers: the switch (on), state.json, secrets/
/var/lib/daedalus-apps/{data,files,home}/             the apps' folders, the plan's files, podman's store; the user daedalus-apps
/etc/systemd/system/daedalus-agent.service            the service
/etc/systemd/user/daedalus-agent-session.service      the session, enabled for one user, lingering
/etc/xdg/autostart/daedalus-agent-tray.desktop        the app, at every graphical login
/usr/local/share/applications/daedalus-agent-tray.desktop   the app, in the list of applications
~/.local/state/daedalus-agent/                        the session's and Claude's logs, claude-recovery.json, gcroots/
```

`data_dir` in config.toml moves state, identity and logs of an installed
agent. `DAEDALUS_AGENT_DATA_DIR` moves the whole directory, config.toml
included, for the process started with it alone — a `serve` and
development knob, which `install` and `uninstall` refuse; its Claude jobs
get names of their own.

### config.toml

`install` writes the first three keys (and `settings_address` and
`settings_key` when `--at` and `--key` name them); every key is
optional, and a top-level key the agent does not know is ignored, so an
older install's file still starts the service. The header of
`src/core/config.rs` is the reference.

0.48 reads and writes the names before it too (`controller_address`,
`controller_pin`, `mode = "controller"`), so an update can be rolled back. The
release after it drops them.

```toml
log_level = "info"        # a tracing filter: "debug" for a bug report; one that is not a filter is refused
search_domains = []       # more domains to ask for _home-settings._tcp
updates = "self"          # self | report | nix: install a newer release, only say one is available, or leave it to nix
# holds = []              # the jobs this computer does for the home
# telemetry = "full"      # full | minimal | off
# data_dir = "…"
# settings_address = "…"  # the computer that keeps the settings, host:port; absent: DNS
# settings_key = "…"      # its key's fingerprint; absent: unpaired
# app_url = "…"            # the app of the box it is linked to, as the box says
allow = []                # what the server may use this machine for: nothing until its owner says so
allow_version = 2         # which names `allow` knew when it was written
```

`minimal` telemetry is the machine and how it is doing — never the drives,
services, browsers, applications or pending updates; `off` reads nothing.
The providers are read at every level.

### What the machine accepts

**Joining gives nothing.** `allow` names what the server may use this machine
for, and `install` writes it empty. Its owner switches each thing on at the
machine: in the app under Settings, or

```
daedalus-agent allow                 # the list, on or off
daedalus-agent allow on providers    # Windows: as an administrator
```

The change is taken at once (the link starts over) and nothing on the link can
write it. `src/core/allow.rs` is the reference.

| entry             | what the server gets |
|-------------------|----------------------|
| `state`           | how the machine is: telemetry, processor, memory, uptime |
| `inventory`       | what is set up on it: open ports, DNS, SSH, shared folders, what starts by itself. Off for a machine that joined before it existed |
| `apps`            | apps in containers (Linux; a Mac's screens do not show it yet) |
| `providers`       | model hosting: the providers' policy, their residency, install and power verbs; not read at all without it |
| `claude_sessions` | the verbs on Claude sessions, their list |
| `tools`           | keep the tools of the home's list here in its versions, and update a copy found with its own installer |
| `remote_control`  | turn Claude remote control on, and restart it |
| `runners`         | turn GitHub Actions runners on, start and stop one |
| `santree`         | turn santree on |
| `awake`           | keep the machine awake |
| `updates`         | say which version runs here, and ask for an update check |
| an integration's ID | run that reader; an ID this agent has no reader for is refused |
| `screenshots`     | take and send pictures of a game's window |

Without `state` the machine still says its name, system, version and this list.
It installs releases of the signed feed by itself whatever the list says. A
controller key rotation is no entry: the key in force signs it.

**Another server, a log-out and a revocation empty the list.** A rotated key
keeps it. A machine joined before the list was needed (0.46 and earlier) keeps
what it did: its first start writes every name down (`src/node/permit.rs`).

### What a computer has

`src/node/inventory/` reads what is set up on the machine, made by Daedalus or
not, each with who can reach it and whose it is: `os::inventory` is the one
reader for each system, the parsers are plain text to plain rows. It is read
when a page asks (`inventory` on the link and on the local socket), changes
nothing and is stored, logged and measured nowhere. Whose a thing is comes from
what Daedalus made (this process, the services `install` registers, on the
server the site's `ownership` export), never from a name; what the system does
not tell is said in `untold`. To see it by hand:
`cargo test --lib this_computer -- --ignored --nocapture`.

### What a computer needs

`src/node/checks/` looks before anything is downloaded or changed: the chip, the
system, the memory and the disk, for apps, models and Claude apart. `needs.rs`
holds every number with where it is from. One that fails keeps its own switch
off and says what to do; the rest works. What cannot be read counts as failed.
`os::here` is the one reader for each system: it only reads.

The same words are under the switch (`allow.switches[].checks` in the status
document), in `daedalus-agent allow` and `status`, and in the refusal of a plan.
Another thing to look at is one more `Check`, with an ID of its own.

### How it is masked and told

A policy is masked before anything reads it, so a refused feature reads as off;
a command is answered with the error code `refused` and words that say who can
switch it on and where. The status document's `allow` carries the switches with
their words, the names the agent did not know, what the policy asks that was
refused, and each refused command with its time and count.

## How an update happens

Once a day, and when the app or the box asks, the agent lists the
repository's `agent-v<semver>` releases newer than its own, neither drafts
nor prereleases, and reads each one's `release.json`, newest first, until
one holds (`src/node/update/`): signed by a key in `RELEASE_PUBLIC_KEYS`
over a context of its own, its version its tag's, carrying this target's
required assets. Unless `updates = "report"`, `update::install` — the
updater's and `update --apply`'s one path — streams each asset beside the
binary as `.new`, keeps it only when size and SHA-256 are the manifest's,
records the probation in `state.json` (nothing is replaced when that
cannot be saved), renames the running binaries to `.old`, moves the new
ones in, and asks the new service binary its version: another version is
rolled back and refused. A swap that fails leaves no probation behind. The
service then exits 3, and its recovery action (`Restart=always`, launchd's
KeepAlive, the SCM's) starts the new binary, whose first start restarts the
app or the session on it too. Claude keeps running in its jobs.

A feed that does not answer is asked again after an hour; the status
document's `last_update_check` is the last time it did answer.
[`e2e-update.sh`](e2e-update.sh) is the proof: the released 0.49.0, built
from its tag, updates itself to this tree and stays, and comes back by
itself from one that keeps dying.

**On a Mac the release is the app.** Its one asset is unpacked into
`.update/stage`, made root's and fenced there — Apple's signature with the
team and fixed identifiers, the manifest's version, the staged service
answering with it — before the two bundles are exchanged in one rename
(`src/node/update/{bundle,slot}.rs`). The disk image is for people.

**Probation.** A signed binary is not trusted until it has run. Each start
of a version on probation under the service manager counts itself, before
config.toml is even read. It has proved itself once its local socket has
been served for two minutes and, when someone is logged on who runs the app
or a session, that has reported; then the `.old` files are retired. A run
that has not within five minutes exits, a failed start; a version that
starts more than three times without proving itself is rolled back at its
next start — the `.old` binaries back, the failed ones `.bad`,
`rolled_back` in `state.json` — and never installed again; a newer release
is. While a version is on probation nothing newer goes over it, and
`update --apply` refuses while the service runs (its instance lock is
held), holding the lock itself while it installs.

**Kept, then applied from the box.** Every agent fetches, verifies and
keeps the newest signed release (`update_ready` in the status document,
"ready" on the Machines page), and installs a release only when the box
applies it: the machine's policy carries `agent_pin`, a version
(`0.40.1`), set from Settings › Machines, per machine or for all. Absent,
nothing is installed. Equal to the running version, the agent holds there.
Newer, it installs exactly that release (the kept one when it is the same,
else that one tag from GitHub), signed, published and on probation like
any. Older, it installs nothing: an apply never downgrades, and the box
refuses to save one older than the release the machine last reported. A
version that is unsigned, missing, rolled back from on this machine, not
a version, or older than `PIN_FLOOR` (0.39.0) installs nothing, and
`last_update_result` says why. `updates = "report"` still wins: the
machine's word is the last. A moved apply asks for a check at once, and
`update --apply` on the command line installs the release the box last
applied (with no policy kept yet, the newest). Agents at 0.39.x read the
key as a pin (they also install the newest when it is absent, and an
older pin), so 0.40.1 is the last release installed that way (0.40.0 was
never published); the way
back is probation's rollback, not an older pin.

## Versions

Two numbers. People see the **release** (`0.6`): `release` in
[`names/names.json`](names/names.json), where every name and address of
Daedalus itself is too. Updates compare the **build** (`0.47.0`): the
crate's version and the tag. A release carries both in `about.json`, an
asset its signed manifest names, so a machine can call a build it does not
run yet by its name; where nothing says the name, the build is shown. The
agents from before 0.47.0 leave that asset alone and show builds.

The version an agent reports names the build exactly. A release is the
crate's version alone (`0.25.0`), built by CI from the tag. Every other
build carries its source as semver build metadata: nix builds the
controller from the crate's own files and passes the start of their store
path's hash as `DAEDALUS_BUILD_ID`, so `build.rs` reports
`0.25.0+src.1a2b3c4d5e6f`, and an engine commit that leaves the crate alone
rebuilds nothing. The updater compares releases alone. Bump `Cargo.toml`
with every change under `agent/src` meant to ship.

## Releasing

Bump `version` in `Cargo.toml` and `app/Cargo.toml`, give the release a name
no release had (`release` in `names/names.json`, and `MARKETING_VERSION` in
`ios/Config/Shared.xcconfig`; the `names` check compares them), run `agent/gate.sh gen` (the app's
generated `constants.ts` carries the version) and `agent/gate.sh`, which also
moves `session-host/interop/Cargo.lock` to it; commit them all, tag
`agent-v<version>` on a commit on `main` whose Agent workflow is green, push
the tag. The tag does not run the checks again: it asks GitHub whether that
commit passed them on `main`, and refuses to release it otherwise. It refuses as
well a commit with which nobody walked the page
[Two computers in ten minutes](../website/src/data/two-computers.json): run
`agent/two-computers.sh` on that commit, once it is on `main`, before the tag. It does every step
in virtual computers (a Linux with KVM and nix) and tells GitHub how it ended.
[`.github/workflows/agent.yml`](../.github/workflows/agent.yml) builds the
Windows binaries, Daedalus Agent.app (universal; zipped for the updater,
and the disk image), the static Linux service for x86_64 and aarch64 (musl,
rustls, no controller) and the x86_64 Linux app, every build `--locked`;
writes `about.json` and `release.json` ([`release.sh`](release.sh)), signs the latter once with `AGENT_SIGNING_KEY` (the
`release` environment, open to `agent-v*` tags only; nobody has to approve
it, so the tag is the release), checks the signature against the compiled-in key, and publishes the release. The tag
and `Cargo.toml` must agree, and the commit must be on `main`.

A version whose `Cargo.toml` carries `[package.metadata.release] draft =
true` is published as a draft, which no agent is offered: try it, then
`gh release edit agent-v<version> -R uru-sh/daedalus
--draft=false --latest`, and drop the table in the next bump.

What no virtual computer shows is walked by a person, once a release, down the
same page: a Mac as the first computer, from the disk image, with its warning
and its password, and the passkey in Safari; a real iPhone, that scans the code and opens both apps; Ubuntu
as the second computer, from `install.sh`, by the app's window and not its commands; and
the installer on Windows, with its warning.

The Mac's bundle is put together by [`macos/package.sh`](macos/package.sh),
codesigned (Developer ID, hardened runtime; identifiers
`me.toscanini.daedalus-agent`, `me.toscanini.daedalus-agent-linux` and
`me.toscanini.daedalus-agent-tray`, fixed for good), notarized and stapled, and checked as a Mac would; the secrets
are the `release` environment's `APPLE_*`. The PR check packages it signed
ad hoc and runs the app's smoke test.

The agent trusts every key in `RELEASE_PUBLIC_KEYS`: the current one and a
spare kept offline. Losing every listed private key strands every installed
agent on its version.

## Developing

[`gate.sh`](gate.sh) runs, in a throwaway rust container, fmt, clippy for
Linux with the controller and without it, the app on Linux, the node and the
controller for Windows (`x86_64-pc-windows-gnu`) and macOS
(`aarch64-apple-darwin`, with zig as ring's C compiler), the shared crate
for iOS (`aarch64-apple-ios`, the same zig), the tests with the
controller's, and the static musl build: `agent/gate.sh
[fmt|check|test|musl|gen|all]`. The tests are platform-neutral — the OS
tools' parsers (`src/telemetry/parse/`), the DNS SRV codec, the units
`install` writes, every OS's Claude job as command lines — and what needs
the machine itself (the service, the power request, the app, `install`,
launchd and the ConPTY) is compile-checked for each target, not run.

What differs per OS lives mostly in `src/os/`: one module per OS exporting
the same names, selected once in `src/os/mod.rs`. Not all of it: a few
hundred `cfg` tests on the target sit outside it: the app (its own
`app/src/os/`), the session host, the binary's entry point and an
integration's own source. Commands whose output is captured under a deadline go through
`src/exec.rs`.

### The app's wire types

The pages' TypeScript types for what the controller answers are generated from the Rust types by
[ts-rs](https://github.com/Aleph-Alpha/ts-rs) into
`ui/src/host/controller/generated/` (`src/ts.rs`, a test of the
controller's build, so no release binary carries it). The test fails when
the files there are not what the Rust generates now, and `agent/gate.sh gen`
writes them. A change to a wire type
is the Rust, `gate.sh gen` and the app's typecheck, in one commit.

## Controller workspace

The existing controller service hosts the portable policy in
`controller-core`. The installation plan assigns one update owner and
one supervisor for local resources. Combined operation is exercised in
fixtures. The current NixOS service keeps its Controller role.

`edge` is a separate Linux binary. It can use `edge-protocol` but cannot
link the agent or controller. Run `sh check-boundaries.sh` from this
directory to check resolved dependencies. The NixOS service mounts only
the private readiness socket directory into the adapter, read-only. The
adapter runs as an unprivileged container user of its own, never as
container root (the operator), and the socket admits only that user's host
uid (`DAEDALUS_EDGE_UID`), through a directory only the operator and the
adapter's group can traverse. It accepts a single versioned handshake
per connection. The metrics reader likewise runs as a user of its own, and
the controller dials its socket only when that uid (`DAEDALUS_QUERY_UID`)
serves it. It has no dispatch or forwarding commands. A failed
probe leaves the machine link and existing API running. The adapter has
no network until a service explicitly requires one.

### Operations

The private web front (`src/service/web/`) answers every browser operation
declared for it (`controller-core/src/operations/`), on its two
channels: the browser's `POST /operations/<id>` and the reader's `GET`. The
controller's own session (`src/service/web/access.rs`) decides each one: role,
origin, content type, envelope and revision. Nothing is handed to the app; a
path or operation the controller does not know is a 404.

A handler (`src/service/web/operations.rs`) takes the envelope's `input` as a
typed value and returns its value serialized:
`{"version":1,"requestId":…,"value":…}`. Every failure is an empty 500;
nothing from the input is echoed or logged. The fixtures beside the handlers
are what the app's own loaders answered, recorded before each was removed.

`updates.changelog` and `updates.nixos_release` need the network, which
the controller does not get. The controller reads what the box runs as the
app reads it (the export's `images.json` and `site.json`, the image
labels) and asks the feed reader, `daedalus-edge --feed-reader` in its own
container (`daedalus-feeds`), over
`/run/daedalus-feeds/feed.sock` with one typed request
(`queries/src/release/wire.rs`). The reader holds no file of the box and
no credential: it resolves the row against the compiled feed catalog, asks
GitHub's API, Garage's forge, endoflife.date or raw.githubusercontent.com
anonymously (https, no redirects, a deadline and a byte limit per request,
an hourly allowance per provider that a quota reply pauses), caches as the
app does (a day at most), and answers with the app's value
(`edge/src/feed/live/`). The controller decodes that into the wire types
and encodes it again. A reader that is down fails that read alone. Parity:
`edge/src/feed/fixtures/feeds.json` holds what the app's own loaders
answered over recorded replies, frozen since 6.2.4 removed them; the
reader's test and the controller's hold their bytes and requests to it.
Two differences are deliberate: a container no feed module names gets no
notes (the app fell back to the image's source label), and a reader's
cached answer is not served past a day.

**Models from outside the house** (AI, "Add a source"): a service or an
address is a record of the controller's (`store/src/sources.rs`), and the
sync that writes the computers' models into LiteLLM writes its rows too
(`controller-core/src/litellm/outside.rs`). Its key is kept by LiteLLM
alone, as a credential named `daedalus-source-<id>`: it passes through the
controller once and is never stored, logged or answered. It is proved
before that by `daedalus-edge --sources-reader`, in a container of its own
with no key and no file of the box. A row added in LiteLLM by hand for a
service a source can be is taken over: its key is copied inside LiteLLM,
the new rows are asked, and only then does the old one go.

**One model name, several computers** (Computers, "What each does"): a name a
person gave to computers has one row in LiteLLM, which leads to the
`daedalus-models` container (`daedalus-edge --models`, bytes only, on a
bridge of its own with LiteLLM), from there to a socket of the controller,
and to one of the computers. `controller-core/src/models.rs` picks it for
each request, from what is known at that moment, and says why;
`src/controller/models.rs` carries the request. It goes over the computer's
direct line (`talk::MODEL`, where the agent asks its owner's settings itself
before and during the answer), or to its address where there is no line or
an older agent. A request that was sent is never sent again: a computer that
stops half way is an error in words, never a whole answer. Waking one, and
paying outside, are two switches of the name, both off. The names, order and
switches are in `site/nodes.json`; the last choice is in memory. What passes
is not stored or logged. A name nobody gave to a computer keeps its own row,
straight to the one computer that offers it.

**Any number of inputs per tab.** A tab's route input and its log input
(`daily/routes.rs`) are joined by the inputs of `daily/inputs.rs`, each its
own id. The board leaves each named field at the value a failed read gives,
for the controller to fill. A fill that fails keeps that value
and logs `tab input unavailable`. The first two:
`database.postgres.version` (`pg_static` through the metrics reader's
`PROMLABEL` frame, then the feed reader's `Vendor` Postgres gap) and
`database.garage.version` (`garage_build_info`, then the `Gap` of binding
`garage`). `src/service/web/fixtures/labels.json` is a golden record of what the
app's loaders made of each Prometheus answer before 6.0.5 removed them
(its recorder, `labels.sh`, was retired in 6.2.4); the test holds the
reader and the controller to it.

`communications.bridge_report` and `communications.matrix_report` read the
status file each stack writes (Proton Bridge's supervisor, the Matrix
bridges' poller). The evaluation passes each
host path, taken from the stack's own `fleet.dashboard` volume, as
`DAEDALUS_PROTON_BRIDGE_STATUS_FILE` or `DAEDALUS_MATRIX_STATUS_FILE`. No
file, or none bound, is the app's `{"status":null,"reporting":false,
"error":null}`; a file over 8 MiB is a 500. `src/service/web/reports.rs`
decodes the file with the same rules as the app's `readSnapshot` and its
decoders: key order, duplicate keys, number formatting, escapes and error
text. Its parity test replays `fixtures/reports/{bridge,matrix}/*` against
`fixtures/reports.json`, recorded from the app's `readBridge` and `readMatrix`
with a fixed clock.

Monitoring › Metrics has a second input, `monitoring.metrics.targets`
(`DAEDALUS_MONITOR_TARGETS_SOCKET`). The
metrics reader asks Prometheus for `/api/v1/targets?state=active` with the
fixed frame `PROMTARGETS`. `daedalus_queries::targets::project` keeps the
app's `loadTargets` shape, `{up, down, list}`, with each `lastError` redacted
and cut to 2048 characters. `fixtures/targets.json` holds the app's answers.
