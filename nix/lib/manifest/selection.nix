# Validate declared edges before evaluating generated service definitions.
{
  lib,
  config,
  options,
  ...
}:
let
  definitions = config.fleet.moduleDefinitions;
  selected = lib.mapAttrsToList (id: _: {
    inherit id;
    enabled = config.fleet.modules.${id}.enable or false;
    module = id;
    node = config.networking.hostName;
  }) definitions;
  providers = lib.concatMap (
    i:
    lib.optionals i.enabled (
      map (role: {
        name = role;
        value = i.id;
      }) (lib.attrNames definitions.${i.id}.provides)
    )
  ) selected;
  roles = builtins.listToAttrs providers;
  # The module a definition comes from, by the file that wrote it
  # (inventory.nix's rule): what lets an action name only its own verb.
  owner =
    file:
    let
      match = builtins.match ".*/(modules|stacks)/([^/]+)/.*" file;
    in
    if match == null then null else builtins.elemAt match 1;
  verbOpt = options.fleet.daedalus.rootVerbs or null;
  verbOwners =
    if verbOpt == null then
      { }
    else
      lib.zipAttrsWith (_: lib.unique) (
        map (d: lib.mapAttrs (_: _: owner d.file) d.value) verbOpt.definitionsWithLocations
      );
  verbs = lib.mapAttrs (name: v: {
    inherit (v)
      unit
      timeoutSec
      selectors
      patterns
      ;
    owners = verbOwners.${name} or [ ];
  }) (config.fleet.daedalus.rootVerbs or { });
  faces = import ./faces.nix { inherit lib; } {
    inherit definitions verbs;
    enabled = id: config.fleet.modules.${id}.enable or false;
    inventory = (import ./inventory.nix { inherit lib; } { inherit config options; }).modules;
    webApps = lib.mapAttrs (_: w: {
      inherit (w) hostname;
      healthPath = w.healthPath or null;
    }) config.fleet.webApps;
    settingOf = id: name: config.fleet.modules.${id}.${name} or null;
  };
  resolved = import ./resolve.nix { inherit lib; } {
    inherit selected roles;
    definitions = lib.attrValues definitions;
    revision = config.system.configurationRevision;
  };
in
{
  options.fleet.moduleDefinitions = lib.mkOption {
    type = lib.types.attrsOf lib.types.raw;
    internal = true;
    default = { };
  };
  config._module.args.appRun = import ./app-run.nix {
    inherit lib;
    inherit (config) fleet;
  };
  # The rail's pages, by the module that fronts each (faces.nix).
  # A generic page shows the logs of every unit its module declares.
  config.fleet.daedalus.viewer.units = faces.viewerUnits;
  config.fleet.export.domains.faces = {
    schemaVersion = 1;
    inherit (faces) data;
  };
  config.assertions = lib.mkBefore [
    {
      assertion = faces.errors == [ ];
      message = "module.json faces: ${lib.concatStringsSep "; " faces.errors}";
    }
    {
      assertion = lib.length providers == lib.length (lib.attrNames roles);
      message = "Multiple active providers for a singleton role";
    }
    {
      assertion = builtins.deepSeq resolved true;
      message = "Module selection failed";
    }
  ];
}
