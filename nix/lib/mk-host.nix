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
      fleet.site.source = site;
      networking.hostName = hostName;
      system.configurationRevision = revision;
    }
  ]
  ++ entries modules "module.nix" false
  ++ entries custom "default.nix" true;
}
