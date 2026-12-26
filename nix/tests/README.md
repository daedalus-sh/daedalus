| `checks.page-shadows` | A host page or slice that would take an engine page's place is refused by name; a host module drawing its own tab, or joining one, is not | `example-host/` (`page-shadows.nix`) |
# Checks

What `nix flake check` proves (locally and in CI on every push). The hosts are
evaluated, never built; `host-scripts` runs the root verbs' scripts in the sandbox
and `agent-scripts` builds them, which is when shellcheck runs.

| Check | Proves | Reads |
|---|---|---|
| `checks.example-host` | The example host evaluates as a whole NixOS system â its `site.json` and non-empty `nodes.json` read by `platform/site.nix` â and every `apps.json` entry, at a version `registry-lib.nix` accepts, maps through `mkApp` | `example-host/` (`example-host/default.nix`) |
| `checks.all-modules` | The same host with every catalog module on still evaluates, and its webhook, builds and deploys stay on without a database of the control plane's own; each integration's tools have a gateway key of their own | `example-host/` + `all-modules/leaves.nix`, `deploy-platform.nix`, `mcp-tokens.nix` |
| `checks.daedalus-minimal` | What `init` writes for a new machine, with its default answers, evaluates as a whole host: the files come from the command itself, and only the modules the control plane does not start without are on, so nothing reaches into one a host may leave off | `agent/init/` + `daedalus-minimal/` |
| `checks.names` | What Daedalus is called is written once: the manifests, plists, workflows, scripts and pages that cannot read `agent/names/names.json` say what it says, and no other file spells an address or an Apple identifier | `agent/names/`, `names/places.json` (`names/check.sh`; `where` prints every place) |
| `checks.enrollment` | Joining is on wherever the control plane is, with nothing set for it: the authority, the first start, the MCP token family. The VPN broker comes with wg-easy alone, LAN discovery only where the box is the LAN's DNS and DHCP server; the host commands pass shellcheck | the three hosts above (`enrollment.nix`) |
| `checks.plan` | The plan: from `plan.json` (which the resolver's own test writes and the agent reads), a field or version a runner does not support is refused, NixOS renders secrets and limits, a folder is where `places.json` says (the agent reads the same cases), a person's folder is never made, who can open an app and what is at each name come from the rows, and a whole host runs the resolver and builds what its plan says or stops | `nix/lib/plan/`, `nix/platform/homes.nix`, `nix/platform/runner/` (`plan.nix`) |
| `checks.parts` | An app of three parts on a real host: one unit each, a network nobody else is on and the guard on it, one door, the order, when each is ready, its arguments and its time to stop. The two scripts behind it run in the sandbox: whether a part answers, and who gets an init process | `parts/modules/board/`, `nix/platform/parts/` (`parts.nix`, `parts.sh`) |
| `checks.front` | One app at a time may leave the proxy for the agent's own front (`fleet.front.apps`): it is gone from the proxy, the DNS and the sign-in, answers on this computer behind a guard, and no other container changes but the two that watch the proxy's addresses. With none named, nothing is there. An app that is open to others, or that the proxy tells who came, is refused | `parts/modules/board/`, `nix/platform/front/` (`front.nix`) |
| `checks.apps-user` | On the host `init` writes, every container and rendered secret belongs to `daedalus-apps`, which has no shell, password, key or other group; a host that names no account keeps them under the person | `nix/platform/apps-user.nix` (`apps-user.nix`) |
| `checks.made-secret` | A secret the computer makes for an app is made once: the start script, run in the sandbox and cut before and after every step, keeps what it finds, notes it, and stops the app when a noted value is gone. A real host's app asks it at every start | `nix/lib/plan/assets/made-secret.sh` (`made-secret.nix`, `made-secret.sh`) |
| `checks.named-values` | A value with a secret in it is filled in at the app's start, in memory: the start script, run in the sandbox, writes the variables and files, uses a new value the next time, and stops the app at a secret that is empty or that a file cannot hold, without printing it. A real host's app that names some has them in its files alone, not in its unit | `nix/lib/plan/assets/named-values.sh` (`named-values.nix`, `named-values.sh`) |
| `checks.container-names` | No file of the catalog names a container of another app: every need is a role, code reads who does it from `fleet.offers` and only for a role it needs. A catalog that breaks each rule is refused | `nix/modules/`, `all-modules/` (`container-names.nix`, `container-names.sh`) |
| `checks.tested` | A version gets into `nix/tested/images.json` only after a day in the server's lock and an hour of healthy running, with the size of every build; a private image never does; a host's own pin stands over the list | `tested/test.sh`, with a lock, a podman and registries made up there |
| `checks.tools` | What `site/tools.json` puts on this computer is on everyone's PATH, in that version, from the address in the tool's file and held to the list's fingerprint; a list that names a tool the engine has no file for, or has no fingerprint, is refused. `nix build .#tools` builds the real ones | `agent/tools/files/`, `all-modules/tools.json` (`tools.nix`) |
| `checks.host-scripts` | The root verbs' scripts, run in the sandbox against temp git repos with nix, nixos-rebuild, curl and gpg stubbed: `site_commit` commits only the files it names; an Apply whose build fails restores its files and never switches; `as_operator` under a unit that is not root runs the command itself, never setpriv | `nix/stacks/daedalus/host/` (`host-scripts/test.sh`) |
| `checks.agent-scripts` | Every host agent script mkAgent assembles from `nix/stacks/daedalus/host/` (and each app's deploy script) passes shellcheck: the scripts are BUILT, which is when `writeShellApplication` runs it. Only the scripts; their runtime inputs come from the binary cache | `example-host/` with the builder on (`agent-scripts/`) |

`checks.formatting` (nixfmt, statix, deadnix) is defined in `flake.nix`.

### Networking

Run `nix flake check` for the policy and allocation fixtures. Run
`nix build --no-link .#vmtest-fence -L` locally on a KVM host before
changing the namespace owner. The disposable VM deliberately fails
readiness, recovers the unit, restarts it and exercises an unexpected
owner exit. Its rootless Podman client has two UIDs with different grants.
The HTTP fixture serves a permitted address, an excluded address and
a TEST-NET address on a private link. No request leaves the VM.

## Local networking checks

Run these VM tests separately from flake evaluation on a KVM host.
Each uses its own rootless Podman instance.

- `nix build --no-link -L .#vmtest-fence` checks tenant admission and owner recovery.
- `nix build --no-link -L .#vmtest-first-start` starts the real controller unit over
  empty directories: a first owner, an authority record and a working MCP token with
  no command run by hand, then each missing part and an older database refused.
- `nix build --no-link -L .#vmtest-first-minutes` is somebody's first ten minutes on
  a Linux where Daedalus was just installed, by a program in a real browser: Start
  here, an owner with a passkey, an app, the app on a phone. Ten times, each from an
  empty disk, with its time. `.#vmtest-first-minutes-stopped` does it with something
  going wrong at each step (a window closed, the power, the network, a full disk, two
  windows), with somebody else on the network who wants the home first, and on a
  computer that has a home. `.#vmtest-first-minutes-nixos` is the same on the server
  `init` writes; only `nixos-rebuild` is a stand-in there. It
  ends with an app that got out of its container: it is `daedalus-apps`, and reads
  neither the owner's home, the settings nor a key. `.#vmtest-first-minutes-models` has two
  computers, and the chat of the first is answered by the model of the second, which
  is then refused, asleep, without that model and cut from its power half way; a
  program stands in for the model server. The first build of each downloads the
  images of the first apps. On a real Mac: `agent/macos/first-minutes.sh`.
- `nix build --no-link -L .#vmtest-two-computers` walks the page of the documentation,
  "Two computers in ten minutes": two computers and a phone, each step of
  `website/src/data/two-computers.json` in its order, with the page's own words pressed
  and read in the browser, and its time. A step that is added, dropped or moved on one
  side alone fails. No release goes out without it (`agent/two-computers.sh`).
- `nix build --no-link -L .#vmtest-folder-disk` keeps an app's folder on a
  throwaway disk (an image file and a loop device in the VM), once under NixOS and
  once under the agent. The app waits while the disk is away, is another one or has
  lost the folder; nothing is made in its place, and it starts when the disk is back.
- `nix build --no-link -L .#vmtest-parts-nixos .#vmtest-parts-agent` runs an app of
  three parts, as the host's own units and in the agent's podman: in order, each part
  killed, the power cut at each step of the start, a part that never answers, another
  app that tries to reach one, and the removal. In the agent's, the page is opened at its
  name, and another user and another app's container are refused.
- `nix build --no-link -L .#vmtest-put-app` puts Memos, with its database and its
  secret, on another computer: a real home, a real agent and the real images. It is
  opened by name, taken off and deleted, with the power cut on both sides.
- `nix build --no-link -L .#vmtest-real-life` is what a computer meets in years, with the
  same home and app: each part killed, an app that keeps crashing, both disks really
  full, nine hours asleep and another network, and the power cut on both sides while
  an app is put there and settings are saved.
- `nix build --no-link -L .#vmtest-remove` puts Daedalus on a clean Debian and takes it
  off again, and compares the whole computer before and after: files, jobs, accounts,
  programs, mounts, firewall and network. With an app that runs, with the data kept and
  found again, with a planted link, a broken service, a read-only disk and the power cut.
- `nix build --no-link -L .#vmtest-front` runs an app that left the proxy: the control
  plane's user gets to it, and no other user, no other app's container.
- `nix build --no-link -L .#vmtest-observe` checks routed IPv4 accounting, traffic
  outside the list, same-bridge exclusion and sampling gaps.
- `nix build --no-link -L .#vmtest-exit` boots a disposable WireGuard peer
  and DNS resolver with synthetic destinations. It checks source addresses,
  bridge names, peer ports, control and metrics before and after tunnel loss,
  exporter restart and namespace renewal. Its storage listeners are HTTP
  stand-ins. Check real database and object-store clients separately.

The last test pulls public images by digest during the build. Compare both
digests in `exit-vm/default.nix` with the target deployment before relying on
the result. All VPN keys are generated inside the VM and disappear with it.
