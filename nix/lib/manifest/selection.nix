# Validate declared edges before evaluating generated service definitions.
{ lib, config, ... }:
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
  faces = import ./faces.nix { inherit lib; } {
    inherit definitions;
    enabled = id: config.fleet.modules.${id}.enable or false;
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
