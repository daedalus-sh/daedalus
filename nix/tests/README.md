# Checks

What `nix flake check` proves (locally and in CI on every push). The hosts are
evaluated, never built; `host-scripts` runs the root verbs' scripts in the sandbox
and `agent-scripts` builds them, which is when shellcheck runs.

| Check | Proves | Reads |
|---|---|---|
| `checks.example-host` | The example host evaluates as a whole NixOS system â its `site.json` and non-empty `nodes.json` read by `platform/site.nix` â and every `apps.json` entry, at a version `registry-lib.nix` accepts, maps through `mkApp` | `example-host/` (`example-host/default.nix`) |
| `checks.all-modules` | The same host with every catalog module on still evaluates | `example-host/` + `all-modules/leaves.nix` |
| `checks.daedalus-minimal` | The control plane and the platform evaluate with the catalog off but for what the control plane needs (`apps`, `registry`, `traefik`; `gatus` for the example site), so neither reaches into a module a host may leave off | `example-host/` + `daedalus-minimal/` |
| `checks.host-scripts` | The root verbs' scripts, run in the sandbox against temp git repos with nixos-rebuild, curl and gpg stubbed: `site_commit` commits only the files it names; an Apply whose build fails restores its files and never switches; `as_operator` under a unit that is not root runs the command itself, never setpriv | `nix/stacks/daedalus/host/` (`host-scripts/test.sh`) |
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

## The deploy platform's ownership gate

`nix build --no-link -L .#vmtest-deploy-gate` runs the box's own gate script
(`nix/stacks/daedalus/assets/deploy-gate.sh`, with its SQL) against a
disposable PostgreSQL 17 in a VM. It checks that a fresh site converges
twice under the Rust writer's first generation, that a writer the owner row
does not name fails and changes nothing, that a site as 6.8.5 left it (the
capture's schema, triggers and three roles, the owner at `rust:2`) converges
at its writer twice with all of those gone and the stale credentials
deleted, that Node's role reads its frozen tables and writes none of them,
that the Apply's `apply_gate` answers the configured writer alone, and that
the gate still converges once a migration has dropped the tables. Run it
after any change to the gate.
