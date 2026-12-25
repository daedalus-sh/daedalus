# What the control plane needs to put an app on another computer
# (/export/placing.json, card 11.6): every app of the catalog as its files
# say it, and what the site chose for it. Which of them can run elsewhere is
# not said here: the resolver answers that, from the app's own words
# (agent/src/controller/placing.rs).
{ config, lib, ... }:
let
  inherit (config) fleet;
  inherit (import ../lib/manifest/folders.nix { inherit lib; }) folders;
  here = import ../lib/manifest/here.nix { inherit lib fleet; };
  rows = import ../lib/plan/rows.nix { inherit lib; } config;
  apps = lib.filterAttrs (_: m: m.kind == "app" && !(m ? form)) fleet.moduleDefinitions;
in
{
  options.fleet.placeable = lib.mkOption {
    type = lib.types.attrsOf lib.types.raw;
    internal = true;
    default = { };
    description = "The modules that are only data, on or off here: their settings, and the texts of their own files.";
  };

  config.fleet.export.domains.placing.data = {
    computer = rows.machine;
    timezone = config.time.timeZone;
    inherit (fleet) images;
    inherit (rows) domains;
    apps = lib.mapAttrs (
      id: m:
      {
        manifest = m;
        # Here, or was: an app whose folder is here has its data here.
        enabled = fleet.modules.${id}.enable or false;
        folders = lib.concatLists (
          lib.mapAttrsToList (
            name: f: lib.optional (f.kind != "cache" && !(f ? owner)) (here.appFolder id name)
          ) (folders m)
        );
      }
      // fleet.placeable.${id} or { }
    ) apps;
  };
}
