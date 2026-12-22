# Application workloads

Every catalog app has one manifest, including apps that are switched off.
The manifest owns stable run IDs, component references, mount identities,
literal settings and service intent. Keep credentials, machine paths, selected
image versions and addresses in the site or runtime.

* Start with Stirling PDF for a private, authenticated HTTP application.
  MySpeed also declares a scrape. MeTube uses an operator-supplied directory
  and an explicit exception for one unauthenticated GET path. Publication
  still needs site policy.
* A native entry must declare its required effects with reasons. Grocy
  imports the shared renderer and adds its isolated login integration.
  Factorio uses native game hosting. A native-only service can declare
  system units without inventing an always-running container.
* Choose one component source per run. A pin references the site's existing
  update record. A build names a local image built by the host. A run's
  journal is the corresponding Podman unit. Native services and timers
  use their declared unit IDs. Scheduled jobs report completion separately
  from HTTP readiness.
* The appRun module argument resolves pins, literal environment and ordered
  mounts from managed state or named data roots. Host adapters supply
  generated files, runtime sockets and device mounts. Declare these targets
  and modes too. Keep host ports and private network allocation in the
  existing network plan. Route auth describes the proxy gate only. A value
  of none can mean the app handles authentication itself.
* An integration reads something on the owner's machines (a game, a player).
  Its folder holds the manifest, the reader the agent runs (`machine/`), what
  the Controller does with it (`controller/`), the shapes both sides share and
  its pages. In the manifest `agent` says which systems it runs on, `tools`
  the connector the gateway shows for `/mcp/<id>`, and `keeps` its tables:
  their keys, and for a detail table whose detail it is and for how many days.
  One line per side registers it: `agent/src/integrations/mod.rs`,
  `agent/controller-core/src/operations.rs` and
  `agent/edge/src/feed/datasets.rs`.

Before rendering, compare required effects with target support using
the reader's unsupported function. An empty difference alone cannot prove
runtime compatibility. Check storage ownership, private reach and the actual
runtime separately. No Compose support is implied.

Run the site tests and flake checks. The example host exercises the public
catalog. Config repositories can also call lib.checkAppWorkloads on their
evaluated host and an evaluation enabling disabled apps. This compares
ownership in both directions, including helpers, routes, probes, database
and secret references. Pass PRIVATE_MODULES to the Rust site test to
validate a separate directory of manifests without copying it into the engine.

## The plan

`resolve.nix` in [lib/plan](../plan) turns a manifest and the site's choices
into the app's entry in its machine's plan: `fleet.plans.<machine>`, one JSON
document with a version. It holds images, folders, environment, addresses,
health, limits, sign-in, route and the names of secrets, never a value.

A runner carries a plan out on its own kind of machine: check, apply,
observe, undo. NixOS builds a converted app from the document and nothing
else (`lib/plan/nixos.nix`), and `platform/runner/nixos.sh` is the only thing
that runs `nixos-rebuild`. A field a runner does not list in `supports` is
refused with its path before anything starts (`lib/plan/check.nix`; the agent
reads the same document in `agent/core/src/plan.rs`). A new field is added in
all three and in `tests/plan.json`.
