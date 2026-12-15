{ lib }:
let
  read = import ../lib/manifest/catalog.nix { inherit lib; };
  roots = [
    ../modules
    ../stacks
  ];
  catalog = read roots;
  definitions = map (e: e.manifest) (lib.attrValues catalog);
  resolution = import ../lib/manifest/resolve.nix { inherit lib; } {
    inherit definitions;
    roles = {
      sign-in = "pocket-id";
      ingress = "traefik";
    };
    selected = lib.mapAttrsToList (id: _: {
      inherit id;
      module = id;
      enabled = true;
      node = "local";
    }) catalog;
    revision = "example";
  };
in
assert
  builtins.attrNames (removeAttrs catalog [ "daedalus" ])
  == builtins.attrNames (builtins.readDir ../modules);
assert catalog.daedalus.manifest.kind == "core";
assert lib.all (
  m:
  builtins.pathExists (catalog.${m.id}.dir + "/${m.icon}")
  || builtins.pathExists (../../app/public + "/${m.icon}")
) definitions;
assert read (lib.reverseList roots) == catalog;
assert !(builtins.tryEval (read (roots ++ roots))).success;
builtins.deepSeq resolution true
