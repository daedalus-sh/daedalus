# updates-plan — what the Rust updaters need from the host (Daedalus 1.0
# area 6.7). Part of the daedalus stack (daedalus.nix holds the switch);
# never imports its siblings.
#
# The update queue, its runs and the computed lists live in the controller's
# store (agent store crate `ownership::updates`, wave 6.7.3), and every
# update verb is driven by the machines in agent/updates (waves 6.7.4–6.7.6):
# the root units call their host/*-run.sh helpers one effect at a time. The
# bash verbs that decided on their own, the switches that chose between them
# and the 6.7.2 comparison of the two were removed in wave 6.7.7.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    verbsDir
    controllerDir
    ;
in
{
  options.fleet.daedalus.claudeCheckOnly = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = ''
      Temporarily restrict the Rust Claude Code pin unit to comparing the
      current pin with the published release. A differing release refuses
      the run before fetching a manifest, changing Git or rebuilding.
    '';
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable (
    lib.mkMerge [
      {
        # The maintenance drivers' journals (version, Claude Code, engine).
        systemd.tmpfiles.rules = [ "d ${verbsDir}/maintenance 0700 root root 30d" ];
        # Every update verb's run is admitted by the store.
        systemd.services.daedalus-controller.environment.DAEDALUS_UPDATES_REQUIRE_STORE = "1";
        fleet.export.domains.updates.data.queue = "store";
      }
      # The engine updater waits for the replacement controller's readiness
      # receipt, which only the private controller writes
      # (agent/src/service/controller.rs): a host without `privateWeb` has
      # no engine update (engine-update.nix).
      (lib.mkIf config.fleet.daedalus.privateWeb {
        systemd.services.daedalus-controller.environment.DAEDALUS_ENGINE_READY =
          "${controllerDir}/engine-ready";
      })
    ]
  );
}
