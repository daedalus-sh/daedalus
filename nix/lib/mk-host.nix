# Hosts that follow their own inputs keep their own package and module pins.
{
  engine,
  nixpkgs,
  nixpkgs-unstable,
  sops-nix,
}:
{
  site,
  hardware,
  hostName,
  modules ? null,
  custom ? null,
  system ? "x86_64-linux",
  revision ? null,
  specialArgs ? { },
  extraModules ? [ ],
}:
let
  inherit (nixpkgs) lib;
  private = import ./manifest/discover.nix { inherit lib; } (lib.optional (modules != null) modules);
  public = import ./manifest/catalog.nix { inherit lib; } [
    ../modules
    ../stacks
  ];
  conflicts = builtins.attrNames (builtins.intersectAttrs public private.index);
  # readDir sees the flake snapshot. Only explicit entry points are modules.
  entries =
    dir: entry: topLevel:
    if dir == null then
      [ ]
    else
      lib.concatLists (
        lib.mapAttrsToList (
          name: kind:
          let
            path = dir + "/${name}";
          in
          if kind == "directory" && builtins.pathExists (path + "/${entry}") then
            [ (path + "/${entry}") ]
          else
            lib.optional (topLevel && kind == "regular" && lib.hasSuffix ".nix" name) path
        ) (builtins.readDir dir)
      );
in
assert lib.assertMsg (
  conflicts == [ ]
) "duplicate module IDs: ${lib.concatStringsSep ", " conflicts}";
lib.nixosSystem {
  inherit system;
  specialArgs = specialArgs // {
    inherit nixpkgs nixpkgs-unstable;
    enginePath = "${engine}/nix";
  };
  modules = [
    engine.nixosModules.default
    hardware
  ]
  ++ extraModules
  ++ [
    sops-nix.nixosModules.sops
    {
      fleet.moduleDefinitions = lib.mapAttrs (_: entry: entry.manifest) private.catalog;
      fleet.site.source = site;
      # Over the one the installer wrote in configuration.nix.
      networking.hostName = lib.mkOverride 90 hostName;
      system.configurationRevision = revision;
      fleet.daedalus.engineRevision = engine.rev or null;
      # Each private module's own page (D19), built into a `local` image.
      fleet.daedalus.modulePages = lib.mapAttrs (_: entry: entry.dir + "/page") (
        lib.filterAttrs (_: entry: builtins.pathExists (entry.dir + "/page")) private.catalog
      );
    }
  ]
  ++ private.imports
  ++ entries custom "default.nix" true;
}
