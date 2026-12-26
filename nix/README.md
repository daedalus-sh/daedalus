# `nix/` — the engine, as NixOS modules

This tree is the operating-system half of daedalus. The app in `ui/` is
the control plane you look at; this is what it stands on and what it
drives.

| Path | What it is |
|---|---|
| `profiles/server.nix` | Optional server defaults. Provision the operator's SSH key before importing `(enginePath + "/profiles/server.nix")`. Enables operator-only key login, fail2ban, compressed swap, journal limits, flakes and weekly store maintenance. Override individual NixOS options in the host. |
| `platform/` | The base every stack rides on, with no enable switches: the rootless-podman runtime and its helpers (`mkRootlessContainer`, `mkDotenvSecret`, `mkSecretRender`, `mkLocalImage`, `pinnedImage`), the publish layer (`fleet.webApps` → reverse-proxy routes, LAN DNS, tunnel routes, health probes; the observability registries), the single-sign-on interface (`identity.nix`: `fleet.sso.*`, `fleet.ssoClients`), the apps registry (`apps-options.nix`: `fleet.apps`), the site constants read from the host's `site/` directory, sops wiring, ZFS and replication mechanisms, mail, git identity, dead-man pings, the nodes (`nodes.nix`: `fleet.nodes`, `fleet.lanDomain`), the weekly lock upgrade, the rows of the home (`homes.nix`: what is at each name and where each thing lives), the apps that left the proxy for the agent's own front (`front/`: `fleet.front.apps`, none until the host names one), what the app needs to put an app on another computer (`placing.nix`), and the export domains the app reads its facts from. |
| `platform/lib/` | Plain libraries imported **by path**, never as modules: `gluetun-lib.nix` (`mkGluetunInstance`), `fleet-lib.nix`, `registry-lib.nix`, `operator-secrets-lib.nix`, `hardening-lib.nix` (the shared systemd sandbox), and the bodies of `mkLocalImage` and `mkSecretRender` (`local-image-lib.nix`, `secret-render-lib.nix`), which `podman.nix` binds. |
| `stacks/daedalus/` | The control plane's own module behind `fleet.modules.daedalus.enable`: `daedalus.nix` (the switch and the published address), `service-keys.nix`, the controller (`controller.nix`, `root-helper.nix`, `claude-logs.nix`), who may join (`enrollment.nix`; `enrollment-vpn.nix` beside wg-easy, `enrollment-discovery.nix` where the box is the LAN's DNS and DHCP server), the image builder (`builder.nix`, `build-agent.nix`, `railpack.nix`), the engine's own updater (`engine-update.nix`), the mover for versions a stack pins as plain strings (`version-update.nix`, fed by `fleet.versionPins`), `self.json`, and the root verbs' scripts (`host/*.sh` — among them apply, build, the image, engine and version updates, secret writes, the nodes' DHCP lines, snapshots, workspaces, power). |
| `modules/<id>/` | The catalog: stacks that have migrated here, each behind `fleet.modules.<id>.enable`, **off by default**. A module brings the mechanism; the host brings the image pin (`fleet.images.<container>`), the secrets (`site/vault/modules/<id>/`) and the policy (who may log in, under what name, reachable off-LAN or not). |
| `tests/` | `example-host/` evaluates the example host (below) as a whole system; `all-modules/` the same host with every leaf switched on; `daedalus-minimal/` the host `init` writes with its default answers. All run in `nix flake check`; nothing is built — `tests/README.md` has the table. |

The root `flake.nix` exports:

- `nixosModules.default` — the whole engine: platform, control plane and
  catalog (every catalog module off). One module, not three: the control
  plane defines options only catalog modules declare;
- `lib.mkHost` — a whole machine from its files (below);
- `packages.x86_64-linux.init` — sets a fresh NixOS up (`agent/init`);
- `templates.config` — the example host under `../example-host/`, the one the
  checks evaluate;
- `lib.path` — this directory as a path, for a host that keeps stacks of
  its own and needs the libraries;
- `packages.x86_64-linux.{daedalus-agent,session-host}` — the two Rust
  binaries the box runs, as the modules build them (`nix/pkgs/`).

Its **modules take nothing from the flake's inputs**, on purpose. The
engine is modules and libraries; the host chooses the nixpkgs they are
evaluated against, imports sops-nix beside them, and hands in
`nixpkgs-unstable` where a module asks for it. An engine that evaluated
against its own nixpkgs would be a second opinion about the system it is a
guest in. The inputs `flake.nix` does declare (`nixpkgs`, `treefmt-nix`,
and — for the checks alone — `sops-nix` and `nixpkgs-unstable`) exist for
this repo's own `nix fmt` and `nix flake check`; a host makes all four
follow its own.

The design rule throughout: **the engine declares, the host defines.**
Nothing in this tree names a user, a domain, an address or a pool. Every
such fact is an option without a default, so a host that forgets one fails
evaluation with the option's name.

## The catalog

Encrypted inputs below are relative to `site/vault/modules/<id>/`. When
upgrading an existing host, move bundles there with their basenames
intact and remove the corresponding Nix file options in the same change.
See the [template](../example-host/site/vault/modules/README.md) for platform filenames.

| Module | What it is | What the host brings beside the switch |
|---|---|---|
| `apps` | The apps platform: every `fleet.apps` entry becomes a container, a route, a database, a deploy loop, scheduled tasks — the control plane's own entry included. | `site/apps.json`; per-app operator secrets in `site/vault/apps/`. The switch is declared in `platform/apps-options.nix`. |
| `app-db` | The shared Postgres cluster (with pgvector), one role and database per tenant, its exporter, a read-only role for the operator's MCP client. | `fleet.images.app-db-exporter` |
| `cloudflared` | The Cloudflare tunnel — public ingress — and the reconciler that keeps the zone's CNAMEs matching the routes. | `credentials.json.sops`, `fleet.images.cloudflared` |
| `factorio` | The headless Factorio server behind OpenFactorioServerManager; the game port is forwarded by the router. | `version` (required), `env.sops`, `fleet.images.factorio` |
| `garage` | Garage, the shared S3 object store: one private bucket and access key per tenant (`fleet.appBuckets`; an app asks with `objectStorage.enable`), a LAN-only S3 route, per-bucket usage metrics; optionally `console`, the garage-ui web console behind its own OIDC client. | `fleet.images.garage`; `console.enable`, `console.authGroups`, `fleet.images.garage-ui` |
| `gatus` | Outside-in uptime and TLS-expiry probing of every published hostname. | `allowedSubjects` (required), `env.sops` (optional), `fleet.images.gatus` |
| `healthchecks` | Dead-man's-switch monitoring of the scheduled jobs. | `env.sops`, `fleet.images.healthchecks` |
| `logging` | Loki and the alloy shipper. Other stacks contribute `fleet.logStacks`, `fleet.logDrops`, `fleet.logFiles`. | `fleet.images.{loki,alloy}` |
| `monitoring` | Prometheus, Grafana, node-exporter, the per-container liveness sweep, the generic dashboards. | `env.sops`, `fleet.images.{prometheus,grafana,node-exporter}`; its own dashboards through `fleet.grafanaDashboardsByFolder` |
| `pihole` | LAN DNS and DHCP (native), every published hostname's local record. | `dhcp-hosts.sops` (optional); the search domain is `fleet.lanDomain` |
| `pocket-id` | The identity provider and the convergence of every declared client. | `env.sops`, `exposeRemotely`, `fleet.images.pocket-id`; `fleet.sso.logoDir` for the host's own stacks' logos |
| `registry` | zot, the box's own OCI registry: builds push, deploys pull. | `env.sops`, `retireRepositories`, `fleet.images.zot` |
| `grocy` | Household ERP: groceries, chores, recipes. | `authGroups`, `exposeRemotely`, `fleet.images.grocy` |
| `intel-gpu-exporter` | Prometheus exporter for an Intel iGPU. | `fleet.images.intel-gpu-exporter` |
| `meeting` | Where two computers join by a short code, and the relay between two that cannot reach each other. | `homes` (whose computers it serves; none by default), `exposeRemotely` |
| `metube` | yt-dlp web UI. | `authGroups`, `fleet.images.metube` |
| `memos` | Short notes, with a database of its own; any computer of the home can run it. | `authGroups`, `fleet.images.memos`, `fleet.images.memos-database` |
| `myspeed` | Internet speed tracker. | `authGroups`, `fleet.images.myspeed` |
| `stirling-pdf` | A PDF toolbox — the first leaf, and the template for one. | `authGroups`, `fleet.images.stirling-pdf` |
| `calibre-web` | Calibre-Web-Automated: the ebook library, its ingest folder and OPDS for e-readers. | `authGroups`, `libraryUser`, `fleet.images.calibre-web` |
| `home-assistant` | The home-automation hub, in the host network namespace for discovery, its recorder on the shared cluster, SSO through a vendored component. | `env.sops` (location and keys), `exposeRemotely`, `fleet.images.home-assistant-llm` |
| `immich` | Photo backup with machine learning: server, ML, its own vector Postgres and redis. | `env.sops`, `exposeRemotely`, `fleet.images.{immich,immich-machine-learning,immich-postgres,immich-redis}` |
| `intercept` | A man-in-the-middle proxy for the box's own containers: each request seen, and answered by a rule or passed through. | `fleet.images.intercept` |
| `nextcloud` | File sync: the app on a locally built image, redis, the cron timer, the database on the shared cluster. | `env.sops`, `exposeRemotely`, `fleet.nextcloud.externalRoots`, `fleet.images.{nextcloud-redis,nextcloud-ffmpeg}` (the second is the base its image is built on) |
| `ryot` | A tracker for what you watch, play and read, signed in through the identity provider. | `env.sops` (optional), `authGroups`, `fleet.images.ryot` |
| `shotter` | The headless-browser lab: the `shot` CLI, the run archive, a screenshot after every app deploy, and post-deploy checks. | `checks` (optional: a directory of `<app>.mjs` drivers), `fleet.images.shotter` |
| `downloads` | The shared VPN exit (gluetun) and Cloudflare solver the content modules hang their download tenants off: one network namespace, a private link per reader. | `wg0.conf.sops`, `authConfig` (optional), `readerModules`, `priorityReaders`, `fleet.images.{gluetun,gluetun-exporter,flaresolverr}` |
| `tv` | The media fleet: Jellyfin outside the exit; Sonarr, Radarr, Prowlarr, Bazarr, qBittorrent, NZBGet and subgen inside it. | `listenerReaders` (optional), `fleet.images.{bazarr,jellyfin,nzbget,prowlarr,qbittorrent,radarr,sonarr,subgen}` |
| `seerr` | Requests for films and shows, handed to Radarr and Sonarr. | `fleet.images.seerr` |
| `recyclarr` | Keeps the *arrs' quality profiles in step with the TRaSH guides. | `env.sops`, `fleet.images.recyclarr` |
| `cleanuparr` | Removes stalled and unwanted downloads. | `fleet.images.cleanuparr` |
| `janitorr` | Proposes media to delete (dry run by default). | `env.sops`, `fleet.images.janitorr` |
| `shelfmark` | A book downloader behind the exit, feeding the library's ingest folder. | `env.sops`, `authGroups`, `fleet.images.shelfmark` |
| `minecraft` | A whitelist-only Paper server, its monitor and backups; the game port is forwarded by the router. | `env.sops` (RCON), `players` (the roster), `fleet.images.{minecraft,minecraft-monitor}` |
| `litellm` | The AI gateway: LiteLLM in front of the model servers, its virtual keys (one per declared client), the MCP registry it fronts (`fleet.services.connectors`), SearXNG for web search, and the route that sends a published MCP path through an edge the host runs. | `configFile` (the model policy, required), `proxyAdminId` (optional), `edge` (optional: the `service` and `url` that sign callers in for published MCP servers; required once one is published), `env.sops`, `fleet.images.{litellm,searxng}` |
| `open-webui` | A chat UI on the gateway, signed in through the identity provider. | `authGroups`, `fleet.images.open-webui` |
| `n8n` | Workflow automation on the shared cluster, signed in through a vendored OIDC hook. | `oidcHook.{rev,hash}` (the hook's pinned commit), `env.sops`, `fleet.images.n8n` |
| `getbased` | A health-records app with its agents (context, library, RAG), the relay and an MCP server on the gateway, each on its own isolated bridge. | `release.{app,agents,relay}` (pinned commits and hashes), `exposeRemotely`, `mcp-env.sops`, `fleet.images.{getbased,getbased-kb}` |
| `matrix` | Synapse with the mautrix WhatsApp and LinkedIn bridges and a read-only MCP reader per network, in a fenced namespace, on private databases. | `whatsapp` and `linkedin` (release, hashes), `statusPackage`, `reader.package`, their `fleet.manualPins` rows, `fleet.images.matrix-synapse`; reservations in `site/network.json` |
| `t3code` | The T3 Code agent workspace server, built from a pinned release, with its own browser. | `release` (version, commit and the four hashes), `selected`, its `fleet.manualPins` row |
| `hermes-agent` | A chat agent on the gateway, fenced to the gateway and web search. | `soul` (the persona file), `mcpServers` and `mcpTools` (optional), `env.sops` (optional), `fleet.images.hermes-agent`; reservations in `site/network.json` |
| `proton-bridge` | Proton Mail Bridge in a fenced namespace, its IMAP and SMTP on loopback only, and room for one client beside it. | `release` (version and hashes), `client` (optional), its `fleet.manualPins` row, `env.sops`; reservations in `site/network.json` |
| `traefik` | The reverse proxy: every published hostname, the forward-auth middlewares, the wildcard certificate. | `env.sops`, `fleet.images.traefik` |
| `verdaccio` | A private npm mirror; the box's app builds install through it. | `fleet.images.{verdaccio-openid,verdaccio-openid-builder}` — the two bases its image is built on |
| `wg-easy` | A WireGuard server and its admin UI; the tunnel port is forwarded by the router, and a peer reaches the forwarded ports and `tunnelHostPorts` at the LAN address. | `env.sops`, `fleet.images.wg-easy` (15.5.0 beside the control plane: its device patch, `stacks/daedalus/assets/device-keys.mjs`, checks the release and wg-easy does not start on another); `tunnelHostPorts` (optional) |

The spine — everything above but the leaves (factorio, garage, grocy,
intel-gpu-exporter, memos, metube, myspeed, stirling-pdf, verdaccio, wg-easy) — is
switched on in `example-host/`, with `stirling-pdf` as the one example
leaf, so a host made from it is a box with a control plane to log
in to. `nix/tests/all-modules` switches on the other leaves.

## Importing it

On a fresh NixOS, `sudo nix --extra-experimental-features "nix-command flakes"
run github:uru-sh/daedalus#init` asks for the machine's name, its address
and the owner's name, writes the configuration, makes its keys, builds it and
switches to it (`agent/init`). [`example-host/`](../example-host/README.md) is
what it writes, with more switched on.

`lib.mkHost` builds the machine from the files:

```nix
nixosConfigurations.box = daedalus.lib.mkHost {
  site = ./site;          # what Daedalus writes, from its pages
  modules = ./modules;    # your own modules, one folder each
  custom = ./custom;      # your own NixOS settings
  hardware = ./hardware-configuration.nix;
  extraModules = [ ./configuration.nix ];
  hostName = "box";
  revision = self.rev or self.dirtyRev or null;
};
```

```
site/site.json              name, domain, addresses, mail, accounts
site/modules.json           which modules are on, and their settings
site/images.lock.json       the exact image of every container you choose yourself
site/network.json           addresses inside the machine that must not move
site/storage.json           where large data lives, and the ZFS table if any
site/infrastructure.json    who provides what (DNS, mail, …)
site/apps.json, nodes.json  the owner's apps and other machines
site/vault/                 every secret, encrypted
custom/host.nix             the owner's account, the checkout, the key
```

### What the host must define

`init` writes the first three and `fleet.config.repo`. The rest is optional until something that is
switched on needs it, and then a missing one fails evaluation naming itself.

| Option | What it is |
|---|---|
| `fleet.operator.user`, `.uid` | The one non-root admin, the person: the checkout, commits, sessions, the control plane. |
| `fleet.appsUser.user` | Whose the containers, their images, their state and their secrets are. `"daedalus-apps"` (what `init` writes) makes that account: no password, no shell, not in `wheel`, closed out of the person's home and the checkout. Unset, it is the person. `apps-podman ps` is podman as that account. Container uid 0 maps to it. |
| `fleet.operator.email` | Optional: the e-mail your identity provider asserts for that person. |
| `fleet.operator.gitName`, `.gitEmail` | Optional. Author of the weekly lock bump, and of every commit daedalus makes (Apply, secrets, updates) while Settings › Site says to commit as the operator. |
| `fleet.config.repo` | Where your configuration checkout lives on disk. |
| `fleet.github.owner` | Optional: the account your app repositories live under. |
| `fleet.github.expectedOwnerId` | Optional. That account's numeric id — the one copy the control plane cannot rewrite. |
| `fleet.site.source` | `./site`. No default. |
| `fleet.data` | Name → path of each bulk-data root. `{ }` is a valid answer. |
| `fleet.places.<app>.<folder>` | Optional: where an app's folder is when it is not in the Daedalus folder (`at`), the disk it is on (`disk`), and whose it is when it is not the app's own (`owner`). The names are in the app's `module.json`. |
| `fleet.mail.smtpHost`, `site/vault/modules/mail/smtp-app-password.sops` | Optional; nothing is mailed without it. The SMTP relay and its encrypted password. |
| `site/vault/modules/git/github-key.sops` | Optional. Encrypted SSH key the box pushes to its forge with. |
| `fleet.gluetun.image`, `.exporterImage` | Only if you build a VPN tunnel with `mkGluetunInstance`: the digest-pinned images. |
| `fleet.images.<container>` | For every catalog module you switch on: the digest-pinned image of each of its containers. Forgetting one fails evaluation naming the key and the upstream repository. |
| `site/vault/modules/<id>/`, `fleet.modules.gatus.allowedSubjects` | A module's own required inputs, read only while it is on (the catalog table). |

And from `site/site.json`, which `platform/site.nix` turns into options
(edit these from the control plane's Settings once it runs):

| `site.json` key | Becomes |
|---|---|
| `identity.baseDomain` | `fleet.baseDomain` — every published host is exactly one label under it |
| `identity.timezone` | `time.timeZone` |
| `identity.hostname`, `identity.owner`, `identity.operator.user` | asserted equal to `networking.hostName`, `fleet.github.owner`, `fleet.operator.user` |
| `network.lanIp`, `.interface`, `.gateway`, `.wanHost`, `.dnsUpstreams` | `fleet.lanIp`, `fleet.lanInterface`, `fleet.gateway`, `fleet.wanHost`, `fleet.dnsUpstreams` |
| `network.dhcp.{active,router,start,end,leaseTime}` | `fleet.dhcp.*` |
| `mail.sender`, `mail.alertTo` | `fleet.mail.sender`, `fleet.mail.alertTo` |
| `cloudflare.{accountId,tunnelId,zoneId}` | `fleet.cloudflare.*` |
| `developer.engineOverride` | read by the host agents at run time, never by nix (below) |
| `modules.enabled.<id>` | `fleet.modules.<id>.enable`, at a priority above the host's own files — only the ids the operator switched from a page; a structural module (`fleet.structuralModules`) named off fails evaluation |
| `modules.web.<webApp>.{label,public}` | `fleet.webApps.<webApp>.hostname` (as `<label>.<baseDomain>`) and `.exposeRemotely`, at the same priority — only the hostnames the operator moved from a service's cog; a webApp this host does not publish fails evaluation |
| `modules.players.<id>` | `fleet.site.players.<id>` — a game server's roster as its page wrote it: `[{ name, uuid, op }]`, both resolved from the vendor first; a stack that reads it takes it as its whole list. An id this host does not import fails evaluation |
| `github.trustedAccounts` | `fleet.github.trustedAccounts` — the accounts besides the App's owner whose installation the token minter gives a READ-ONLY token and whose repositories may have a runner (`[{ login, id }]`: the id decides, `login` is the last name known); any other installation of a public App gets none |

plus files beside it: `site/apps.json` (the app registry),
`site/nodes.json` (the approved nodes — id, name, OS and what each offers,
read into `fleet.nodes`; optional, a box without machines has none) and
`site/vault/cloudflare-api-token.sops` (the one API token; the engine
renders it for every consumer).

Optional, null or empty by default: `site/vault/modules/hc-ping/ping-key.sops`,
`site/vault/modules/claude/mcp.json.sops`, `fleet.claude.mcpServers`, `fleet.zfs.datasets` (empty: no ZFS mechanism
at all), `fleet.zfs.arcMaxBytes`, `fleet.ddns.enable` (ddclient for
`fleet.wanHost`), `fleet.backup.replications`, `fleet.autoupgrade.inputs`,
`fleet.daedalus.routerProduct`, `fleet.daedalus.routerAdminUrl` (default
`https://<gateway>/`), `fleet.builder.npmMirrorHost`,
`fleet.upgradeGuard.*`, `site/vault/modules/daedalus/service-keys.sops`
(the encrypted dotenv of read-only API keys the stacks name in
`fleet.dashboard.<id>.serviceKeys`), `fleet.reservedLabels` (labels under
the domain no app may take: the engine reserves `hooks`; add any you publish
outside the box), `fleet.litellmBaseUrl` (set by the stack that runs an LLM
gateway).

### Reboot-level changes

`platform/upgrade-guard` never lets a generation that moves the kernel,
initrd, kernel-module tree, ZFS major.minor, systemd major or D-Bus
implementation be activated live. Every generation carries the check
(`fleet-switch-guard`, a pre-switch check, so a hand-typed `nixos-rebuild
switch` meets it too); the Apply and the updaters ask it after their build
and end `done` / `reboot-required` instead of switching; the weekly upgrade,
which only ever runs `boot`, logs it. Take such a change with
`nixos-rebuild boot` and a reboot (`NIXOS_NO_CHECK=1` is nixpkgs' deliberate
override). For the reboot itself: `fleet-upgrade-preflight [--target
<toplevel>]` (read-only readiness checks, PASS/WARN/FAIL) and
`upgrade-selfcheck`, which after a boot armed by writing the new toplevel to
`/var/lib/upgrade-guard/armed` checks the box, mails the result and, on
failure, reboots onto the bootloader's persistent default — so pin that to
the old entry and boot the new one with `bootctl set-oneshot`.
`fleet.upgradeGuard.bootFallback.enable` adds the stage-1 half on a systemd
initrd (a hung or failed initrd force-reboots; `panic=30`).

`fleet.upgradeGuard.nightlyReboot.enable` takes that reboot every night
(`at`, default 04:00) without a person: `fleet-nightly-reboot` runs the
preflight, arms the selfcheck itself and reboots onto whatever is installed
for the next boot. A boot that passes commits the default entry and says
nothing; one that fails is rebooted away from and mailed. A degraded pool, a
full ESP, a running rebuild or a missing sops identity fail the unit instead
of rebooting; a host check (someone is playing) puts it off a night.

### Moving the engine

`fleet.daedalus.follow` says which engine a host moves to. `releases`, the
default: the newest published release, its signature checked by the agent,
never an older one; the `daedalus` input is `github:<owner>/<repo>`, and the
lock holds it at the release's tag. `main`: the newest commit of the branch
the input names, for a host that builds from its own clone. A host that
follows releases refuses a clone as its input.

Both are looked for once a day (`daedalus-image-freshness`), and with
**Check now** on the Updates page.

**System › Updates › Daedalus** moves the host's pinned input; where it is a
local clone, that is fast-forwarded first. The Rust driver in
[agent/updates](../agent/updates/src/engine.rs) decides every step. It
waits for the readiness receipt the new controller writes. Keep the host repository clean and disable any
engine override. A local engine branch ahead of the remote, or uncommitted
work that would require moving the checkout, stops the update.

The [host adapter](stacks/daedalus/host/engine-run.sh) stages the lock and
site files in a disposable archive. The installed driver checks the new
engine's [file requirements](../agent/updates/src/site-files.json) and
applies supported migrations there. It builds the staged host before
committing the lock and migrated files together. It then rebuilds that
exact commit and checks the switch guard.

The root update unit survives replacement of the controller. It verifies
the active generation, the controller's store readiness receipt for this
boot, service invocation and process, and HTTPS health through the LAN
proxy. A failed activation triggers a compensating commit and a switch
back to the compatible files and engine. If the result is uncertain,
check the original run, the host Git history, the active generation and
`journalctl -u 'daedalus-engine-update@*'` before taking another action.
Keep current access revocations intact. The [VM test](tests/engine-update-vm/)
covers failures before and after replacement.

For a manual pin change when the site files already meet the target
engine's requirements, run the following in the host repository.

```
nix flake update daedalus      # re-pin to the newest commit (follow = "main")
git add flake.lock
sudo nixos-rebuild test        # then: switch, commit, push
```

To try the engine clone you are editing, without committing it: turn on
`developer.engineOverride` (Settings › Developer). It is a switch, not a
path — the clone is the one nix names for the box, since root builds
whatever it is pointed at. While it is on, an Apply builds and **tests**
against that tree — never
switches — and the image and engine updates refuse; a banner says so on
every page, and a reboot comes up on the last switched generation. By
hand:

```
sudo nixos-rebuild build --override-input daedalus path:/path/to/your/clone
```

`build` or `test`, never `switch`: an activated override is a generation no
commit can reproduce. A flake sees only git-**tracked** files — in your
configuration and in the engine alike — except through `path:`, which
copies the directory as it stands.

### The control plane's files

There is no image. The agent and the browser's files are two packages of the
engine source the configuration locks: `nix/pkgs/daedalus-agent.nix` (Rust) and
`nix/pkgs/controller-assets.nix` (the React build, with the page folders of the
modules this host enables, its dependencies fetched by the hash the file
names). The controller serves the second from the store, each asset under its
content hash. A rebuild builds both before it activates anything, so a failed
build refuses the switch and the running control plane stays; pinning the
engine pins the control plane, and the previous generation holds the previous
one. `CONTRIBUTING.md` has the development loop.

### The controller

`stacks/daedalus/controller.nix` runs the agent (`agent/`, built by
`nix/pkgs/daedalus-agent.nix` from the crate's own files) on the box
itself with every job of the home (`holds`): `daedalus-controller.service`, as the
operator. Its config.toml is generated and linked at
`/var/lib/daedalus-agent/config.toml`, the agent's fixed Linux path, from a
root-owned directory, so the operator's process cannot rewrite its own
policy; the unit restarts when that file changes. State and logs live under
`<stateRoot>/apps/daedalus/controller`, the one place it writes besides
`/run/daedalus-controller` (`ProtectSystem=strict`, home read-only, no setuid:
the root helper is its only way to root). Everything it asks of systemd,
logind or the nix daemon goes over a socket, so none of that is blocked; no
`MemoryDenyWriteExecute`, because `claude` runs under it. A switch that moves
it restarts it, which ends nothing: browsers reconnect, and the Claude units
it started are transient user units that outlive it.

The metrics page (`/healthz`, `/nodes/metrics`) binds the LAN address only,
`fleet.lanIp:fleet.daedalus.statusPort` (default 7787), and is opened on none: the
Prometheus container reaches it through the containers' host alias, which
arrives at the host's own address rather than loopback. The `nodes` job
scrapes every connected machine's telemetry from it as one target.

The other machines' links reach it on `0.0.0.0:<fleet.daedalus.controllerPort>`
(default 7788, TLS with both keys pinned), opened in the firewall on
`fleet.lanInterface` only, and handed to `fleet.modules.wg-easy.tunnelHostPorts`
so a WireGuard peer reaches it at the LAN address too. It advertises
`<fleet.wanHost>:<port>`, which the LAN resolver answers with the LAN address;
`<hostName>.<lanDomain>` would not do, since the resolver answers its own
host's name itself and not with the LAN address. Off the LAN and the tunnel
that name resolves to the WAN address, where nothing is forwarded, so such a
machine fails closed. The resolver publishes the same as
`_home-settings._tcp.<lanDomain>` (`fleet.dnsSrv`; a change to that list
restarts pi-hole at the switch). Its `identity.key`, what every machine pins,
is made on first start in the data directory above, on the state tree the
host snapshots and replicates, so a restore brings the same key back. The
install lines carry `controller.{advertise,public_key}`.

**Claude remote control.** The controller runs the box's one `claude
remote-control`, in the configuration checkout, as the transient user unit
`daedalus-claude-rc`. Only one can serve a directory: a second one there is
refused at registration ("This folder is already served by a terminal `claude
remote-control` on this device") and exits, so never start another in the
checkout beside it. The `claude` it runs is the one of the list of tools
(below), found on the service's PATH. Its unit gets the user
manager's environment plus, from the agent, `HOME` and this service's PATH with
`~/.local/bin` in front (so `/run/wrappers`, sudo for sessions that rebuild, is
on it) and the user manager's PATH after it (bash, git, ssh). A session's
`SHELL` is the user manager's or the login shell, never `sh`: Claude Code runs
commands only through bash or zsh. Never add `DISABLE_TELEMETRY`,
`DO_NOT_TRACK`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`,
`DISABLE_GROWTHBOOK` or `ANTHROPIC_BASE_URL` to either environment: each
silently disables remote control.

**Tools** (`platform/tools/`, `platform/lib/tool-lib.nix`). Claude Code, Codex and
T3 Code are the same version on every computer. A file per tool,
`agent/tools/files/<id>.json`, says where its maker puts each system's build;
the host's `site/tools.json` says the version, its fingerprints and on which
computers (`home` is this one). What names `home` is built from the maker's own
build and put on everyone's PATH; `fleet.tools.packages.<id>` is the package.
The other computers get theirs from their agent. The list is changed on
Computers › Tools, which commits it, builds and switches
(`stacks/daedalus/tools-update.nix`). Adding a tool is adding its file; try it
with `nix build .#tools`. A host that turns `fleet.modules.t3code` on needs
`t3code`, `claude-code` and `codex` in that list.

**Tested versions** (`tested/images.json`, `platform/lib/tested-images.nix`). The
image of each public app that a server has run well, by its fingerprint. A host
that pins an app in `site/images.lock.json` keeps its pin; for one it does not
pin it runs the tested one, which then moves with the engine. The agent carries
the same file for the computers without NixOS. A version gets in with

```
nix run .#prove-images -- /etc/nixos .     # on the server, from a checkout of the engine
```

and a commit of the file. `tested/prove.sh` says what counts as proven; it takes
only images a public module names in its `module.json` with a `repository`, and
says which it left and why. Run it before a release.

**Claude's logs** (`stacks/daedalus/claude-logs.nix`) reach Loki as
`fleet.logFiles` sources: `claude-rc.log` as `unit="daedalus-claude-rc.service"`,
and every `claude-session-*.log` (not the rotated `.log.1`) as
`unit="claude-session"`, one `filename` label each. On the way they lose ANSI
escapes; the status box's repaint (it redraws about once a second, idle or
not: the frames, the indented session rows, the banner hints); and every line
carrying `tool_result` — with `--verbose` a session's transcript is in this
output, and those lines hold what a tool returned, secrets a session read
included. The full transcripts are in `~/.claude/projects`. The journal
pipeline's URL-credential redaction (`modules/logging`) is repeated there,
since a file source skips it. The page's Connection board reads the
`[HH:MM:SS]` event lines.

**The root helper** (`stacks/daedalus/root-helper.nix`) is ARCHITECTURE.md's
"The root helper": nix renders `fleet.daedalus.rootVerbs` into its table, has
the helper itself check that table at build time (`--check-table`), and
asserts what only the evaluation can see — each unit a verb can start exists,
is enabled, is a oneshot that does not `RemainAfterExit`, and has no path unit.

### The session host

`stacks/daedalus/session-host.nix`, off unless the host sets
`fleet.daedalus.sessionHost.enable = true`: santree's remote projects on the
box (`session-host/`, built from the crate's own files, santree's crates by
the git rev its `Cargo.lock` names). `daedalus-session-host.service` runs as
the operator with the operator's login environment, and is never restarted by
a switch (`restartIfChanged = false` — its PTYs are its children); the root
verb `session-host-restart` is how a new build takes over. It listens on
`0.0.0.0:<fleet.daedalus.sessionHost.port>` (default 7789) with the
controller's exposure — the firewall on `fleet.lanInterface` only, and
`tunnelHostPorts` — and admits the node keys in
`fleet.daedalus.sessionHost.allowList`, a file the controller writes in its
own data directory. Its `host.key` and `status.json`
(`fleet.daedalus.sessionHost.statusFile`, what the controller reads) live in
`<stateRoot>/apps/daedalus/session-host`. An admitted node is root on the
box: see `ARCHITECTURE.md`, trust boundaries. The module's header and the
crate's README are the full story.

## What is NOT done yet

- **The rest of the reference host's stacks.** The spine — everything a
  box needs to log in to its control plane — is in the catalog, and eight
  leaves beside it. About
  twenty-three more stacks (media, home automation, the AI cluster, VPN
  tenants, small tools) are still in the reference operator's private
  configuration; each moves as `.claude/rules/nix-engine.md` §7 describes,
  and none is needed for a box to run.
- **The generic dashboards know no pools.** The storage and overview
  dashboards name a box's pools, so they are the host's (contributed through
  `fleet.grafanaDashboardsByFolder`); a pool-agnostic version, templated
  over `fleet.zfs.datasets`, would let them return to the engine.
- **Engine-shipped default pins were considered and declined.** A pin in
  this tree could never be moved by the control plane's updater, and two
  sources of truth for one image would drift. The host keeps every pin; a
  future `init` resolves the first set.
- **No `init`.** The template is a start; resolving pins, creating secrets
  and the first switch are by hand.

For editing this tree: `.claude/rules/nix-engine.md`.
