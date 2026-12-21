# daedalus-agent

The box's presence on a machine it does not run: a Windows service, a
macOS launchd daemon or a Linux systemd service, with a tray / menu bar app
beside it where there is a desktop. It

- **holds the machine awake** while the box's policy says so — a Windows
  power request (`powercfg /requests`, plus the plan's sleep and hibernate
  timers set to never), a macOS IOKit assertion (`pmset -g assertions`), a
  logind inhibitor on `sleep:idle` in block mode on Linux
  (`systemd-inhibit --list`; block mode refuses a suspend the user asks for
  too, while the policy holds);
- **keeps one connection to the controller**, the box's own agent, and
  talks to nothing else (see "The link to the controller");
- **listens on nothing, loopback included**: the tray, the session and the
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
  commands (check for updates, update Claude Code, restart Claude). The
  last policy is kept in `policy.json`, so a restart starts from it. What
  the box may ask is bounded by the machine's own `allow` (see "What the
  machine accepts");
- **reads League of Legends and Age of Empires II** while they are played,
  and takes a picture of the game's window every five seconds, for the
  box's Gaming pages and their MCP tools — each unless `allow` leaves it
  out, and none with `telemetry = "off"`;
- **runs Claude Code's remote control** the way the box runs its own, as a
  job of the OS that outlives the agent, keeps the roster of Claude
  sessions with its three verbs, and brings back the sessions a restart of
  the server ended (see "Claude outside the agent");
- **shows itself in the tray** (see "The menu");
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
NixOS, the same Linux code built with the `controller` feature (no node's
release carries it) and configured by nix. It runs the local socket,
telemetry, the session (inside the service), the app's API socket, the
listener for the machines' links and the metrics page — and no link of its
own, self-update, keep-awake, tray or installer (`install` and `uninstall`
refuse there). A node's build refuses `mode = "controller"`.

## Controller mode

`mode = "controller"` is the agent on the box: one process as the operator
(`daedalus-agent run` under systemd; `serve` is the same in a terminal),
with

- **the app's API socket** (`src/controller/api/`): a unix socket the
  app's container mounts, served to the agent's own uid and the host uids
  `api_allowed_uids` lists, newline-delimited JSON, versioned by `hello`,
  fixed verbs only. The method table, the limits, the capabilities and the
  events are the header of `src/controller/api/mod.rs`; every type, with
  golden tests pinning its JSON, is `src/api/wire.rs`, from which the app's
  TypeScript is generated (see "The app's wire types");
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
  its socket: `root.run`, `root.follow`, `root.runs`, each run's lines and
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
  pins Claude Code on the box.

With no controller above it, nix writes the controller's own policy:

```toml
mode = "controller"
telemetry = "minimal"                    # full | minimal | off

[controller]
claude_remote_control = true             # default false: the box never starts a second Claude by surprise
claude_workdir = "/home/op/projects/x"   # absent: the most recent trusted project
claude_unit = "daedalus-claude-rc"       # its user unit; absent: daedalus-claude-rc
api_socket = "/run/daedalus-controller/api.sock"  # absent: $XDG_RUNTIME_DIR/daedalus-agent/api.sock
api_allowed_uids = [100999]              # host uids served besides the agent's own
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
unit, which outlives it, is re-attached); a `LimitNOFILE` with room for 16
API connections and 64 links; the link's port open to the LAN alone, the
metrics page's to none; a `claude_unit` no other unit uses, and
`nix-store` on its PATH (see "The claude a job runs, pinned").

## The crates

Two, one workspace. `core/` (`daedalus-core`) is what a machine needs to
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
  net.rs             the Dialer: direct, or through the tunnel alone
  ipc/               the one envelope (rpc.rs), line framing (jsonl.rs), deadlines that do not move (deadline.rs)
src/
  lib.rs             the module list, grouped as below
  bin/               daedalus-agent (the service and its verbs), daedalus-agent-tray (feature `tray`)
  service/           agent_main: the instance lock, a role's parts started, the workers,
                     the awake hold (HoldKeeper), an update's probation, the Windows tray watchdog
  session.rs         the Claude session: supervises the server, reports to the service (Session, Watcher)
  tray/              the tray: the Tray and its clicks; model.rs (what each row says, tested),
                     menu.rs (the menu built and drawn), elevate.rs (pairing behind the OS's prompt)
  core/              config.toml, the role table, paths, the persisted state, the machine's facts, the log;
                     shared/ — what the service's threads share, one hub per concern, each its own lock —
                     and status.rs, the status document built from it
  ipc/               doors that know their callers (door.rs), the local socket (local/)
  node/              a machine's side: the link (link.rs), a log-in (enroll.rs) and its tunnel's file (tunnel/),
                     pairing (pair.rs), the awake hold (power.rs), its settings (settings.rs), providers/, runners/,
                     santree's door (santree.rs), self-update (update/)
  controller/        the box's side, feature `controller`, Linux only: api/, the machines' links (link/),
                     key rotation (rotation.rs), session_host.rs, root/ (relay and helper), metrics_page.rs
  api/               the app↔controller contract both sides share: wire.rs, the version, capabilities
  link/              the keys the service follows and their files; wire.rs, the golden tests of the messages
  claude/            Claude Code: the supervisor, the roster, the session verbs, recovery, gcroots
  telemetry/         the machine's document, its parsers, Prometheus text
  jobs/              a Claude job of the OS, as pure command lines; os/*/jobs.rs make the calls
  os/                everything that differs by OS, one module per OS exporting the same names
  identity.rs        the key's file (sealed, private); net.rs, the machine's adapter
  dns.rs, discover.rs, exec.rs, http.rs, private.rs, procfs.rs, time.rs, util.rs
```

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
builds no C crypto library; Windows builds none at all, and the gate checks
it. Each end presents a certificate made from its ed25519 identity key;
there is no CA and no hostname. A key is shown as the SHA-256 of its public
key, four hex characters to a group (`3f2a:9c01:…`); a node id is the first
sixteen hex characters of the same digest.

**Where it connects, and whom it trusts.** The address is config.toml's
`controller_address`, else the SRV record `_daedalus-controller._tcp` under
the search domains DHCP handed out (and `search_domains`). The key is
config.toml's `controller_pin`, which `install --pin` or `pair` writes (a
Mac's log-in) and nothing else supplies — nothing is trusted on first use.
A machine without a pin is **unpaired** and dials nobody. A controller that
presents another key is refused, and the status page and the tray say
**controller key changed**.

**Enrollment.** A key the app has not approved waits PENDING: the machine
shows both fingerprints to compare before an admin approves it on Settings
› Machines; approval upgrades the open connection and sends the policy. A
revoked key is told so and disconnected. Once approved the machine pushes
its status, telemetry, Claude report and roster, and providers document,
each on change and at least every minute; the controller sends the policy
and commands, each acknowledged at once.

**Rotating the controller's key** (`src/controller/rotation.rs`).
`controller.rotate` makes a new key beside the old one and signs, with the
OLD key, the statement that the new one succeeds it. Until the grace period
ends the listener presents each machine the key it pins (the machine names
it in the TLS server name), and every connection under the old key gets the
statement once: the machine checks it against the key its handshake just
proved, re-pins `controller_pin` in config.toml in place, and reconnects.
A machine that was off all along, or older than 0.19.0, is re-pinned by
hand. Rotation is no way out of a compromised key — whoever holds it can
sign a statement of their own; a leaked key is replaced by pinning a new
one on every machine (`pair --pin`).

**Files that hold trust.** `identity.key`, `config.toml` and `policy.json`
are read only when their owner is trusted (SYSTEM or Administrators on
Windows, root or the agent's own user elsewhere), and `install` refuses a
data directory or config someone else made. Every file the agent writes is
written whole or not at all, never through a planted link
(`util::write_atomic`). The key is its owner's alone — 0600 on unix, a
protected DACL on Windows — set as it is created.

## Logging in (macOS)

A Mac does not pair: it **logs in**, from the menu bar's "Log in…", and
gets a WireGuard tunnel of its own to the box — an ordinary client of the
box's wg-easy — through which alone it reaches the controller's link and
the session host, at home or away. A Mac with a pin but no tunnel config is
logged out, and dials nobody. `src/node/enroll.rs` is the reference for the
flow and who may run each step.

1. "Log in…" asks for the app's address, and the service answers with the
   Mac's key, fingerprint and a PKCE challenge; the verifier stays in the
   service's memory.
2. The browser opens the app's enroll page; the operator signs in, sees a
   consent page naming the Mac and its full key, and confirms — or
   declines, and nothing changes.
3. The app approves the node, makes its wg-easy client and sends the
   browser to a loopback callback with a single-use code. The menu bar asks
   for an administrator's password once and runs `daedalus-agent
   enroll-finish CODE` as root: the service redeems the code with its
   verifier, keeps the client config in `tunnel.toml` (root's, 0600) and the
   pin and the controller's in-tunnel address in config.toml, and links
   through the tunnel.

"Log out" tells the controller (the app deletes the wg-easy client) and
forgets the log-in: pin and address out of config.toml, the tunnel down,
`tunnel.toml` and the kept policy deleted. A Mac the box revokes forgets
it the same way. On a Mac, Remote Control stays off after logout and
before the first policy. At startup the tray asks the service for the
effective policy, including local restrictions. If the service is unavailable,
the tray waits with Remote Control off. It reports any existing unmanaged
Claude job without stopping it.

**The tunnel** (`core/src/tunnel/`) runs in the service: boringtun and
smoltcp on one thread — no utun device, no route — reaching one address,
the box's, and dialling nothing else. Linux builds the same code, so its
tests and `e2e-tunnel.sh` (against a real wg-easy) run there; Windows
builds none of it.

## The local socket

The tray, the session and the verbs (`daedalus-agent status`, `claude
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
(`src/ipc/door.rs`). There is no pairing method: naming the controller is
an administrator's.

**santree's socket** (`src/node/santree.rs`, macOS and Linux):
`run/santree.sock` beside it, served to root and the user who installed the
agent only — a connection there is a shell as the operator on the box. For
each connection the agent opens TLS 1.3 to the box's session host
(`session-host/`), proving this machine's key and pinning the host's from
its policy, and pipes the bytes without reading them; its first line says
`ok`, or why not (`santree_off`, `host_key_changed`, `unavailable`).

## The menu

The menu (`src/tray/`) has one fixed shape, so it redraws in place while it
is open: a header with a status dot (green connected; amber connecting,
waiting for approval, an update restarting, the hold or Claude not
running, a setting that did not take; red the service silent,
disconnected, the box's key changed, revoked; grey logged out), the
version, Dashboard… (macOS, Windows), Open Daedalus and this machine's page, the three switches, then
Connection ▸, Claude ▸, santree ▸, Updates ▸, Troubleshoot ▸, and Log in…
/ Pair with the box…, Uninstall… (a Mac) and Quit. A Mac's rows carry
Lucide glyphs (ISC, `assets/LICENSE-lucide`; `macos/icons/`); Windows draws
no glyphs and has no santree rows. Quitting ends the menu alone.

**The switches** — Keep awake, Claude Remote Control, santree on the box —
are the machine's own settings and the box decides them
(`src/node/settings.rs`): a click asks the service, which sends the link's
`policy_request`; the switch shows the value on its way until the box's
policy carries it, and why when it does not within 30 seconds. santree ON
is never sent: it opens the page in Daedalus where an admin confirms it.
Only the user who installed the agent (or root) may change them; on Windows
every user at the desktop may change the two there.

What the tray stands over is the OS's choice: on Windows and macOS it runs
the session itself, in the user's desktop session with the user's Claude
login; on Linux the session is a user unit of its own and the tray only
shows it (GTK 3 and `libayatana-appindicator3`, x86_64 desktops; without
them it says so and exits).

## The dashboard

The menu bar app has a window on macOS and Windows (`src/tray/window/`):
everything the agent does, in one place. Open it from Dashboard… in the
menu, by opening Daedalus Agent.app while it runs (macOS), or from
Daedalus Agent in the Start menu (Windows: the tray with `--window`,
made by the service). Closing it hides it; the app runs on.

It shows the connection and the tunnel, the link's traffic in and out by
message kind, Claude and its sessions, the runners, the games being read,
the providers, this machine's telemetry, both processes' CPU and memory,
and the two logs as they are written. It changes everything the menu
does, and the app's own preferences (`src/tray/prefs.rs`, the user's,
never sent to the box): the menu bar icon shown or hidden, and the theme.
With the icon hidden the window is the way back in.

The page is three files compiled into the tray (`assets/`), in the OS's
own web view through wry (WKWebView, WebView2), served on a scheme of its
own and nothing else: no navigation away, no network. A feed thread reads
the service's `dashboard` method once a second while the window is open.
`src/tray/window/dev/` previews the page in a browser on a mock feed.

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
restart on failure) and the tray under the Run key; writes `config.toml`
if there is none; and starts the service. It gives the data directory a
protected DACL (Users may read the kept policy; the key, config.toml,
`agent.lock` and the service's logs are SYSTEM's and Administrators'
alone). Nothing opens in the firewall.

On a Mac (macOS 13 or newer), as the user whose Claude Code should run
there: download the disk image (the website's "Download for Mac", or the
newest release's `daedalus-agent-macos.dmg`), drag **Daedalus Agent** into
Applications and open it. One administrator prompt says what it installs
and for whom; then "Log in…" joins the box. Its `install` copies the bundle
into a staging folder only root can reach, makes it root's, checks its
identifier, its version and that its service answers with that version,
and only then exchanges it into `/Library/Application Support/daedalus-agent/`,
which launchd runs from: the service as a LaunchDaemon, the menu bar app
as a LaunchAgent, both under the app's name in System Settings › Login
Items. It records the user it serves (`installer.json`), which a later
install changes only with `--replace-operator`. "Uninstall Daedalus
Agent…" logs the Mac out and removes the jobs and both copies of the app;
the data directory stays.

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
`/opt/daedalus-agent/bin` (the tray beside it on x86_64), and `install`
writes the service's unit (root, `Restart=always`), the session's user
unit — enabled for the user who ran `sudo`, with lingering on, so Claude
runs with nobody logged in — and the tray's XDG autostart entry.
`uninstall` removes them, stops the Claude server and turns lingering off
again if `install` turned it on; binaries, config and identity stay.

Re-running either script replaces the binaries and keeps the config,
except the two keys `--controller` and `--pin` (`-Controller`, `-Pin`)
set. Neither installs a release older than `MIN_VERSION`.

### Pairing

Windows and Linux pair; a Mac logs in. A machine installed without a pin
is unpaired: the service, session and tray run, but it dials nobody
(`src/node/pair.rs`). Three ways to pair it, each with the key Settings ›
Machines shows:

- **The installer asks** at its end, where it has a terminal.
- **`daedalus-agent pair --pin KEY [--controller HOST:PORT]`**, as root or
  an administrator: config.toml written through `install`'s own writer, and
  the running service told to read it again (`link.reload`); the link
  starts over under the new keys at once. `pair --check` exits 0 when
  paired.
- **The tray's "Pair with the box…"**, while unpaired: it checks the
  pasted key (or a whole pair or install line), then runs `pair`
  **elevated**, behind the OS's own prompt — UAC, the administrator
  password, polkit's `pkexec` (`src/tray/elevate.rs`). Pairing asks what
  `install` asks because the controller a machine trusts commands its
  service.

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
- **Windows**: a process detached from the tray, recorded by pid AND
  creation time so a new tray never adopts a later process with the same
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
  box asking (the tray's Quit) stays off until the next logon or an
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

## Verbs

```
daedalus-agent install [--controller HOST:PORT] [--pin FINGERPRINT]
                                    register and start the service, the session and the tray (administrator / sudo);
                                    without --pin the machine runs unpaired. macOS: from inside Daedalus Agent.app,
                                    no --pin (the Mac logs in); --installer-uid UID, --replace-operator
daedalus-agent pair --pin FINGERPRINT [--controller HOST:PORT]
                                    trust that controller key (administrator / sudo); pair --check. Not on macOS
daedalus-agent enroll-finish CODE   (macOS, Linux) a log-in's last step, as root; the menu bar runs it
daedalus-agent uninstall [--app]    stop and remove them; macOS --app: log out and remove the app too
daedalus-agent run                  the service's entry point (the SCM, launchd, systemd — and nix for the controller)
daedalus-agent serve                the same in the foreground, in a terminal
daedalus-agent session              the Claude session without a tray: the Linux user unit
daedalus-agent status               the running agent's status document, through the local socket
daedalus-agent update [--apply]     check the release feed now; --apply installs, with the service stopped
daedalus-agent claude restart       ask the session to restart `claude remote-control`
daedalus-agent claude-holder "…"    (Windows) a resumed session's pseudo-console; the tray starts it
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
C:\Program Files\daedalus-agent\daedalus-agent-tray.exe   the tray, started at logon
C:\ProgramData\daedalus-agent\config.toml                 local knobs, never policy; edit and restart
C:\ProgramData\daedalus-agent\state.json                  the last update check and install, an update on probation, a version rolled back from
C:\ProgramData\daedalus-agent\identity.key                the machine's key
C:\ProgramData\daedalus-agent\policy.json                 the last policy the controller sent
C:\ProgramData\daedalus-agent\agent.lock                  held while the service runs: one per data directory
C:\ProgramData\daedalus-agent\providers\              a provider install's journal, its installers (the last good one kept), the user's manual-off
C:\ProgramData\daedalus-agent\logs\agent.log.*            the service's daily log
\\.\pipe\daedalus-agent                                   the local socket
%LOCALAPPDATA%\daedalus-agent\logs\                       the tray's and the session's logs, claude-rc.log, claude-session-<uuid>.log
%LOCALAPPDATA%\daedalus-agent\{jobs\,claude-recovery.json} each Claude job's record; the sessions to resume
```

macOS:

```
/Library/Application Support/daedalus-agent/Daedalus Agent.app   what launchd runs (root's): the service, linked from /usr/local/bin, and the menu bar app
/Library/Application Support/daedalus-agent/.update/             root's alone: stage/, old/ (until the new one proves itself), bad/
/Library/Application Support/daedalus-agent/{config.toml,state.json,identity.key,policy.json,installer.json,agent.lock,logs/}
/Library/Application Support/daedalus-agent/tunnel.toml          the log-in's WireGuard config (root's, 0600); absent: logged out
/Library/Application Support/daedalus-agent/run/{agent,santree}.sock
/Library/LaunchDaemons/me.toscanini.daedalus-agent.plist         the service's job
/Library/LaunchAgents/me.toscanini.daedalus-agent-tray.plist     the menu bar app's job
/Applications/Daedalus Agent.app                                 the user's copy: opening it shows the dashboard, or installs; the menu bar app keeps it at the installed version
~/Library/Logs/daedalus-agent/                                   the menu bar app's and Claude's logs
~/Library/Application Support/daedalus-agent/{jobs/,claude-recovery.json}
```

Linux:

```
/opt/daedalus-agent/bin/daedalus-agent{,-tray}        the service (.old / .new / .bad as above) and, on x86_64, the tray
/var/lib/daedalus-agent/{config.toml,state.json,identity.key,policy.json,session.json,agent.lock,logs/}
/var/lib/daedalus-agent/run/{agent,santree}.sock
/etc/systemd/system/daedalus-agent.service            the service
/etc/systemd/user/daedalus-agent-session.service      the session, enabled for one user, lingering
/etc/xdg/autostart/daedalus-agent-tray.desktop        the tray, at every graphical login
~/.local/state/daedalus-agent/                        the session's and Claude's logs, claude-recovery.json, gcroots/
```

`data_dir` in config.toml moves state, identity and logs of an installed
agent. `DAEDALUS_AGENT_DATA_DIR` moves the whole directory, config.toml
included, for the process started with it alone — a `serve` and
development knob, which `install` and `uninstall` refuse; its Claude jobs
get names of their own.

### config.toml

`install` writes the first four keys (and `controller_address` and
`controller_pin` when `--controller` and `--pin` name them); every key is
optional, and a top-level key the agent does not know is ignored, so an
older install's file still starts the service. The header of
`src/core/config.rs` is the reference.

```toml
update_check_secs = 600   # how often the release feed is asked
log_level = "info"        # a tracing filter: "debug" for a bug report; one that is not a filter is refused
search_domains = []       # more domains to ask for _daedalus-controller._tcp
updates = "self"          # self | report: install a newer release, or only say one is available
# mode = "node"           # node | controller
# telemetry = "full"      # full | minimal | off
# data_dir = "…"
# controller_address = "…" # host:port; absent: DNS
# controller_pin = "…"     # the controller key's fingerprint; absent: unpaired
# app_url = "…"            # the app a Mac last logged in to
# allow = […]              # what the box may ask of this machine; absent: everything
```

`minimal` telemetry is the machine and how it is doing — never the drives,
services, browsers, applications or pending updates; `off` reads nothing.
The providers are read at every level.

### What the machine accepts

`allow` is the machine's bound on the box: the features it names are the
only ones the box may turn on here or drive. Absent, everything is
allowed, as before it existed; `allow = []` refuses all of them. It is
read when the service starts (restart it after an edit) and nothing on
the link writes it. `src/core/allow.rs` is the reference.

```toml
allow = ["claude_sessions", "remote_control", "runners", "providers",
         "santree", "league", "aoe", "screenshots"]
```

| entry             | what the box may do here |
|-------------------|--------------------------|
| `claude_sessions` | the verbs on Claude sessions, and update Claude Code |
| `remote_control`  | turn Claude remote control on, and restart it |
| `runners`         | turn GitHub Actions runners on, and start one |
| `providers`       | model hosting: the providers' policy, their residency, install and power verbs; the providers are not read at all without it |
| `santree`         | turn santree on |
| `league`          | run the League of Legends reader |
| `aoe`             | run the Age of Empires II reader |
| `screenshots`     | take and send pictures of a game's window |

Keeping awake, telemetry (its own key), the update check and a controller
key rotation are not entries. A policy is masked before anything reads it,
so a refused feature reads as off; a command is answered with the error
code `refused`, which the controller hands on to the app as it is. The
status document's `allow` carries the list, the names the agent did not
know (a typo refuses what it meant, and stops nothing), what the box's
policy asks that was refused, and each refused command with its time and
count — the box's copy of it is what its page reads. An entry a later
release adds is refused where the list does not name it.

## How an update happens

Every ten minutes, and when the tray or the box asks, the agent lists the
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
tray or the session on it too. Claude keeps running in its jobs.

**On a Mac the release is the app.** Its one asset is unpacked into
`.update/stage`, made root's and fenced there — Apple's signature with the
team and fixed identifiers, the manifest's version, the staged service
answering with it — before the two bundles are exchanged in one rename
(`src/node/update/{bundle,slot}.rs`). The disk image is for people.

**Probation.** A signed binary is not trusted until it has run. Each start
of a version on probation under the service manager counts itself, before
config.toml is even read. It has proved itself once its local socket has
been served for two minutes and, when someone is logged on who runs a tray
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

The version an agent reports names the build exactly. A release is the
crate's version alone (`0.25.0`), built by CI from the tag. Every other
build carries its source as semver build metadata: nix builds the
controller from the crate's own files and passes the start of their store
path's hash as `DAEDALUS_BUILD_ID`, so `build.rs` reports
`0.25.0+src.1a2b3c4d5e6f`, and an engine commit that leaves the crate alone
rebuilds nothing. The updater compares releases alone. Bump `Cargo.toml`
with every change under `agent/src` meant to ship.

## Releasing

Bump `version` in `Cargo.toml`, run `agent/gate.sh gen` (the app's
generated `constants.ts` carries the version) and `agent/gate.sh`, which also
moves `session-host/interop/Cargo.lock` to it; commit them all, tag
`agent-v<version>` on a commit on `main`, push the tag.
[`.github/workflows/agent.yml`](../.github/workflows/agent.yml) builds the
Windows binaries, Daedalus Agent.app (universal; zipped for the updater,
and the disk image), the static Linux service for x86_64 and aarch64 (musl,
rustls, no controller) and the x86_64 Linux tray, every build `--locked`;
writes `release.json`, signs it once with `AGENT_SIGNING_KEY` (the
`release` environment, the operator the required reviewer), checks the
signature against the compiled-in key, and publishes the release. The tag
and `Cargo.toml` must agree, and the commit must be on `main`.

A version whose `Cargo.toml` carries `[package.metadata.release] draft =
true` is published as a draft, which no agent is offered: try it, then
`gh release edit agent-v<version> -R daedalus-sh/daedalus
--draft=false --latest`, and drop the table in the next bump.

The Mac's app is put together by [`macos/package.sh`](macos/package.sh),
codesigned (Developer ID, hardened runtime; identifiers
`me.toscanini.daedalus-agent` and `me.toscanini.daedalus-agent-tray`, fixed
for good), notarized and stapled, and checked as a Mac would; the secrets
are the `release` environment's `APPLE_*`. The PR check packages it signed
ad hoc and runs the menu bar app's smoke test.

The agent trusts every key in `RELEASE_PUBLIC_KEYS`: the current one and a
spare kept offline. Losing every listed private key strands every installed
agent on its version.

## Developing

[`gate.sh`](gate.sh) runs, in a throwaway rust container, fmt, clippy for
Linux with the tray and the controller, Linux as the static service is
built (neither), Windows (`x86_64-pc-windows-gnu`) and macOS
(`aarch64-apple-darwin`, with zig as ring's C compiler), the shared crate
for iOS (`aarch64-apple-ios`, the same zig), the tests with the
controller's, and the static musl build: `agent/gate.sh
[fmt|check|test|musl|gen|all]`. The tests are platform-neutral — the OS
tools' parsers (`src/telemetry/parse/`), the DNS SRV codec, the units
`install` writes, every OS's Claude job as command lines — and what needs
the machine itself (the service, the power request, the tray, `install`,
launchd and the ConPTY) is compile-checked for each target, not run.

What differs per OS lives mostly in `src/os/`: one module per OS exporting
the same names, selected once in `src/os/mod.rs`. Not all of it: a few
hundred `cfg` tests on the target sit outside it, the tray (`src/tray/`)
most of all, then the session host, the binary's entry point and the League
source. Commands whose output is captured under a deadline go through
`src/exec.rs`.

### The app's wire types

The app's TypeScript types for everything the controller's API answers,
takes and pushes are generated from the Rust types by
[ts-rs](https://github.com/Aleph-Alpha/ts-rs) into
`app/src/host/controller/generated/` (`src/ts.rs`, a test of the
controller's build, so no release binary carries it). The test fails when
the files there are not what the Rust generates now, and `agent/gate.sh gen`
writes them. The app's runtime decoders are held to the generated types at
compile time (`app/src/lib/contract/decode.ts`), so a change to a wire type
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

### Dormant daily metric check

The controller build has a manual `check-daily PRIVATE_DIRECTORY` diagnostic.
Its input is the existing automation reader token on stdin. Use a fresh
private directory (0700), the controller's `DAEDALUS_WEB_HOST` and
`DAEDALUS_WEB_ASSETS`, and the site's time zone. It asks the running private
web socket for `tab.read` on Network Proxy. This exercises the real legacy
reader authorization. A successful reply must match the request ID,
tab and window. This is a one-use automation check. It cannot authorize
a browser session or move a dispatch row.

After `daily.sock` appears, start one separate `daedalus-edge --daily-reader`
with that directory mounted read-only at `/run/queries`, the same host UID
and access to `prometheus:9090`. Give it no ingress configuration, user
credentials or access to the controller sockets. It consumes one fixed
frame and exits. The regular ingress container never starts a reader.
No monitoring provider means this check is unavailable.

This explicit check makes a second upstream read and reports counts only.
Normal page loads do no extra work. Before serving this series, replace
the legacy input in the loader, retain browser authorization and ensure
the same request cannot fetch the input twice.

### Dispatch

The private web front (`src/service/web/`) routes every browser operation
the catalog lists, on its two channels: the browser's `POST
/operations/<id>` and the reader's `GET`. By default the app serves all of
them but those whose app handler is gone (`controller-core/catalog/rust-browser.json`),
which the controller serves whatever the table says: `Catalog::load` starts
them at `rust`, and `assign` refuses `node` or `both` for them. Until the app is retired (6.10.1) the host's `site/dispatch.json`
says who serves each one that is moving: `node`, `both` or `rust` (the file,
and what the evaluation refuses: nix/README.md, "The controller"). The
applied table reaches the controller whole as `DAEDALUS_DISPATCH`, one JSON
object, and `Catalog::assign` (`controller-core/src/operations.rs`) applies
it: a browser operation at `rust` or `both` must not be a sign-in door and
must have a handler in `src/service/web/operations.rs` (the ids with one are
`controller-core/catalog/rust-handlers.json`, which the evaluation checks the
file against), and at `both` it must be a read. Any other id is a tab input,
which the controller fills through its `DAEDALUS_<TAG>_SOCKET` (the host sets
one for each input at `rust`); an input may be at `both` only when
`controller-core/catalog/compared-inputs.json` lists it ("Tab inputs at
`both`" below), and any other is refused. A malformed table, a duplicate id
or any refusal stops the
controller at start: it never serves part of a table.

**`both`.** The app serves the request exactly as for `node`, with no
authorize-only header, and its reply goes to the browser unchanged. Only on
its 200 does the front then run the handler on the same input, off the
request's path, rebuild the envelope with the same `requestId`, and compare
the two bodies byte for byte. It logs `dispatch comparison` with the
operation id and one verdict, `match`, `mismatch`, `rust-refused-input` or
`rust-failed` (a warning unless it matched), and never the input or either
value. A reply over 8 MiB or one that cannot be read is a 502.

**Who serves what.** `GET /api/dispatch`, for an administrator's browser
(the same check of the app as the log viewer: the bootstrap with a fresh
`x-controller-viewer` echo), answers `{"version":1,"requestedError":…,
"operations":[{id, effective, requested, pending, reason}]}`: the owner this
controller applied, the one the checkout's `site/dispatch.json` asks for
now, whether that change waits for the next Apply, and why, in a sentence.
It carries ids and owners alone.

The app stays the authority. For an operation at `rust` the front sends the
app the request it would have forwarded, plus `x-controller-authorize-only:
<32 hex, fresh per request>`. `app/src/core/dispatch.ts` runs every check
it runs today (actor, role, origin, content type, required role, envelope,
revision) and, where all pass, answers `204` with the same header echoed and
calls no handler. The front runs its handler only on that 204 with exactly
one matching echo. A refusal (401, 403, 412, any non-2xx) reaches the
browser as the app sent it; any other success (no echo, a wrong one, a 200)
is a 502. No grant is kept. The header is not on the inbound allow-list,
and the app refuses it beside a daily challenge or on bootstrap.

A handler takes the envelope's `input` as a typed value and returns its
value serialized, so the reply is byte for byte what `dispatch.ts` writes:
`{"version":1,"requestId":…,"value":…}`. Every failure is the app's empty
500; nothing from the input is echoed or logged. Each handler has a parity
test against the app's own output: `settings.timezones`, the first, against
`src/service/web/fixtures/timezones.json`, which
`src/service/web/fixtures/timezones.sh` writes by running the app's
TypeScript in a throwaway node:24.

`updates.changelog` and `updates.nixos_release` need the network, which
the controller does not get. The controller reads what the box runs as the
app reads it (the export's `images.json` and `site.json`, the image
labels) and asks the feed reader, `daedalus-edge --feed-reader` in its own
container (`daedalus-feeds`, started when either id is Rust-owned), over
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

**Tab inputs at `both`.** The app computes the input as for `node` (the
controller sends it no challenge for it) and its reply reaches the browser
unchanged. On a 200 for the tab the input belongs to, the controller reads the
same input through its own reader, off the request's path, from
`DAEDALUS_<TAG>_COMPARE_SOCKET`, and logs `dispatch comparison` with the
input's id and one verdict, `match`, `mismatch` or `rust-failed`, counted in
`daedalus_dispatch_comparisons_total`. The two reads are a moment apart, so a
field that moves between them is a mismatch the reader did not cause. The
comparisons are `src/service/web/daily/compare.rs` (a test holds its list
equal to `compared-inputs.json`).

**Any number of inputs per tab.** A tab's route input and its log input
(`daily/routes.rs`) are joined by the inputs of `daily/inputs.rs`, each its
own id. At `rust` the controller names them in `x-controller-inputs`
beside the challenge (prefix `inputs-` when the tab has no other); the app
admits only ids its `tabInputs` (`app/src/core/bridge.ts`) gives that tab,
and each loader leaves its fields at the value its own read gives when that
read fails, for the controller to fill. A fill that fails keeps that value
and logs `tab input unavailable`. At `both` the controller fills a copy of
the app's reply and compares the input's fields. The first two:
`database.postgres.version` (`pg_static` through the metrics reader's
`PROMLABEL` frame, then the feed reader's `Vendor` Postgres gap) and
`database.garage.version` (`garage_build_info`, then the `Gap` of binding
`garage`). `src/service/web/fixtures/labels.json` is a golden record of what the
app's loaders made of each Prometheus answer before 6.0.5 removed them
(its recorder, `labels.sh`, was retired in 6.2.4); the test holds the
reader and the controller to it.

`communications.bridge_report` and `communications.matrix_report` read the
status file each stack writes (Proton Bridge's supervisor, the Matrix
bridges' poller). While either is at `both` or `rust`, the evaluation passes
its host path, taken from the stack's own `fleet.dashboard` volume, as
`DAEDALUS_PROTON_BRIDGE_STATUS_FILE` or `DAEDALUS_MATRIX_STATUS_FILE`. No
file, or none bound, is the app's `{"status":null,"reporting":false,
"error":null}`; a file over 8 MiB is a 500. `src/service/web/reports.rs`
decodes the file with the same rules as the app's `readSnapshot` and its
decoders: key order, duplicate keys, number formatting, escapes and error
text. Its parity test replays `fixtures/reports/{bridge,matrix}/*` against
`fixtures/reports.json`, which `fixtures/reports.sh` writes by running the
app's `readBridge` and `readMatrix` with a fixed clock.

Monitoring › Metrics has a second input, `monitoring.metrics.targets`
(`DAEDALUS_MONITOR_TARGETS_SOCKET`, or `_COMPARE_SOCKET` at `both`). The
metrics reader asks Prometheus for `/api/v1/targets?state=active` with the
fixed frame `PROMTARGETS`. `daedalus_queries::targets::project` keeps the
app's `loadTargets` shape, `{up, down, list}`, with each `lastError` redacted
and cut to 2048 characters. `fixtures/targets.sh` records the app's answers.
