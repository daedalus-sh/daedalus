# What the controller takes from the stacks' dashboard contributions
# (`fleet.dashboard.<id>.env`): the status files its Communications and T3 Code
# readers open, Shotter's directory, and the file with the token `shot daedalus`
# reads with (agent/src/service/web/sole.rs). Never a second declaration of where a stack keeps its files.
# Beside them the check that every tab input a module provides is one the
# controller knows.
# Part of the daedalus stack (daedalus.nix holds the switch); never imports
# its siblings.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  # Every tab input the controller can fill: id -> the tag of its
  # DAEDALUS_<TAG>_SOCKET variable. A module still names its own inputs in
  # fleet.daedalus.metricInputs, inside its switch; this is what exists.
  inputs = builtins.fromJSON (builtins.readFile ../../../agent/controller-core/catalog/inputs.json);
  # A provided input the catalog does not know, or knows by another tag.
  uncatalogued = lib.filterAttrs (
    id: tag: (inputs.${id} or null) != tag
  ) config.fleet.daedalus.metricInputs;

  dashboard = lib.attrValues config.fleet.dashboard;
  envOf = name: lib.findFirst (v: v != null) null (map (d: d.env.${name} or null) dashboard);
  # The controller's variable -> the contribution's.
  files = {
    DAEDALUS_PROTON_BRIDGE_STATUS_FILE = "PROTON_BRIDGE_STATUS_FILE";
    DAEDALUS_MATRIX_STATUS_FILE = "MATRIX_STATUS_FILE";
    DAEDALUS_T3CODE_STATUS_FILE = "T3CODE_STATUS_FILE";
    DAEDALUS_DEPLOY_SHOTTER = "SHOTTER_DIR";
    DAEDALUS_READER_TOKEN_FILE = "READER_TOKEN_FILE";
    DAEDALUS_READER_UID = "READER_UID";
  };
in
{
  config = lib.mkIf config.fleet.modules.daedalus.enable {
    assertions = lib.mapAttrsToList (id: tag: {
      assertion = false;
      message = "fleet.daedalus.metricInputs.${id} = \"${tag}\" is not in agent/controller-core/catalog/inputs.json: add it there with the same tag.";
    }) uncatalogued;
    systemd.services.daedalus-controller = {
      # The feed pages read the config checkout's history with it
      # (agent/src/service/web/feeds.rs).
      environment.DAEDALUS_GIT = lib.getExe pkgs.git;
      serviceConfig.Environment = lib.mapAttrsToList (name: path: "${name}=${path}") (
        lib.filterAttrs (_: path: path != null) (lib.mapAttrs (_: envOf) files)
      );
    };
  };
}
