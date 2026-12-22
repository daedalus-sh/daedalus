# The plans (what each machine runs, one document per machine: lib/plan,
# lib/manifest/README.md) and this machine's runner, which carries its own
# out. Every converted module adds its app to `planned` and NixOS builds it
# from what `plans` gives back, never from the module.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  check = import ../../lib/plan/check.nix { inherit lib; };
  # This machine is the only one that runs apps, and its runner is NixOS.
  machine = config.networking.hostName;
  runner = import ../../lib/plan/nixos.nix { inherit lib; };
in
{
  options.fleet = {
    planned = lib.mkOption {
      type = lib.types.attrsOf lib.types.raw;
      internal = true;
      default = { };
      description = "Each app's resolved entry (lib/plan/resolve.nix).";
    };
    plans = lib.mkOption {
      type = lib.types.attrsOf lib.types.raw;
      internal = true;
      readOnly = true;
      description = "One document per machine, already accepted by its runner. Names of secrets, never values.";
      default.${machine} = check runner {
        version = 1;
        inherit machine;
        apps = config.fleet.planned;
      };
    };
    runner.package = lib.mkOption {
      type = lib.types.package;
      internal = true;
      readOnly = true;
      description = "`fleet-runner`: check, apply, observe and undo this machine's plan (nixos.sh). Nothing else runs `nixos-rebuild`.";
      default = pkgs.writeShellApplication {
        name = "fleet-runner";
        runtimeInputs = [
          config.system.build.nixos-rebuild # the system's own: ng, named nixos-rebuild
          config.nix.package
          config.systemd.package
          pkgs.gawk
          pkgs.jq
        ];
        text = builtins.readFile ./nixos.sh;
      };
    };
  };
}
