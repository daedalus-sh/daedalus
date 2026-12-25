# The list of tools (site/tools.json), on this computer: each tool whose
# `computers` names the home is built from the maker's own build, held to the
# fingerprint in the list, and put on everyone's PATH. The other computers get
# the same versions from their agent (agent/tools). The control plane writes
# the list and rebuilds (stacks/daedalus/tools-update.nix); the one before is
# the generation before.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.fleet.tools;
  toolLib = import ../lib/tool-lib.nix { inherit lib pkgs; };
  list =
    if builtins.pathExists cfg.file then
      builtins.fromJSON (builtins.readFile cfg.file)
    else
      {
        schemaVersion = 1;
        tools = { };
      };
  here = lib.filterAttrs (_: entry: entry.computers ? home) list.tools;
  file = id: toolLib.files + "/${id}.json";
in
{
  options.fleet.tools = {
    file = lib.mkOption {
      internal = true;
      type = lib.types.path;
      default = config.fleet.site.source + "/tools.json";
      defaultText = "site/tools.json";
      description = "The list. A home that has none yet has no tools.";
    };
    packages = lib.mkOption {
      type = lib.types.attrsOf lib.types.package;
      readOnly = true;
      description = "Tool id → its package, for each tool site/tools.json puts on this computer.";
    };
  };

  config = {
    assertions = [
      {
        assertion = list.schemaVersion == 1;
        message = "site/tools.json has format ${toString list.schemaVersion}, which this engine does not read.";
      }
    ]
    ++ lib.mapAttrsToList (id: _: {
      assertion = builtins.pathExists (file id);
      message = "site/tools.json names the tool ${id}, and this engine has no file for it.";
    }) here;

    fleet.tools.packages = lib.mapAttrs (
      id: entry: toolLib.build id (builtins.fromJSON (builtins.readFile (file id))) entry
    ) (lib.filterAttrs (id: _: builtins.pathExists (file id)) here);
    environment.systemPackages = lib.attrValues cfg.packages;
  };
}
