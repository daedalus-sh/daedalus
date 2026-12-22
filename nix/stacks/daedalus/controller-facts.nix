# What the controller takes from the stacks' dashboard contributions
# (`fleet.dashboard.<id>`: env vars and read-only directory mounts): the status
# files its Communications and T3 Code readers open, and the settings of its
# enrollment doors (agent/src/service/web/site/enroll.rs). Never a second
# declaration of where a stack keeps its files. Beside them the check that
# every tab input a module provides is one the controller knows.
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
  # The host path of a file named by a path inside one of the contribution's
  # mounts. Null when no enabled stack names it: the reader then answers as
  # with no such stack.
  hostFile =
    name:
    let
      value = envOf name;
      mounts = map (
        volume:
        let
          parts = lib.splitString ":" volume;
        in
        {
          host = builtins.elemAt parts 0;
          inner = builtins.elemAt parts 1;
        }
      ) (lib.concatMap (d: d.volumes) dashboard);
      mount = lib.findFirst (m: value != null && lib.hasPrefix (m.inner + "/") value) null mounts;
    in
    if mount == null then null else mount.host + lib.removePrefix mount.inner value;
  # A setting as the stack gives it: empty is unset.
  setting =
    name:
    let
      value = envOf name;
    in
    if value == "" then null else value;
  # The controller's variable -> the contribution's.
  files = {
    DAEDALUS_PROTON_BRIDGE_STATUS_FILE = "PROTON_BRIDGE_STATUS_FILE";
    DAEDALUS_MATRIX_STATUS_FILE = "MATRIX_STATUS_FILE";
    DAEDALUS_T3CODE_STATUS_FILE = "T3CODE_STATUS_FILE";
  };
  settings = {
    DAEDALUS_CONTROLLER_WG_EASY_URL = "WG_EASY_URL";
    DAEDALUS_CONTROLLER_WG_EASY_CREDENTIALS = "WG_EASY_CREDENTIALS";
    DAEDALUS_CONTROLLER_ENROLLMENT_OWNER = "DAEDALUS_ENROLLMENT_OWNER";
  };
  present = lib.filterAttrs (_: value: value != null);
in
{
  config = lib.mkIf config.fleet.modules.daedalus.enable {
    assertions = lib.mapAttrsToList (id: tag: {
      assertion = false;
      message = "fleet.daedalus.metricInputs.${id} = \"${tag}\" is not in agent/controller-core/catalog/inputs.json: add it there with the same tag.";
    }) uncatalogued;
    systemd.services.daedalus-controller = {
      environment = {
        # The feed pages read the config checkout's history with it
        # (agent/src/service/web/feeds.rs).
        DAEDALUS_GIT = lib.getExe pkgs.git;
      }
      // present (lib.mapAttrs (_: setting) settings);
      serviceConfig.Environment = lib.mapAttrsToList (name: path: "${name}=${path}") (
        present (lib.mapAttrs (_: hostFile) files)
      );
    };
  };
}
