# Discovery order is by ID, independent of root order. A native entry can
# explicitly order its imports. Helpers and assets are never executed.
{ lib }:
roots:
let
  catalog = import ./catalog.nix { inherit lib; } roots;
  entries =
    root:
    lib.concatLists (
      lib.mapAttrsToList (
        id: kind:
        let
          dir = root + "/${id}";
          native = dir + "/module.nix";
          data = dir + "/module.json";
          hasNative = builtins.pathExists native;
        in
        lib.optional (kind == "directory" && (hasNative || builtins.pathExists data)) {
          inherit id;
          value =
            assert lib.assertMsg (
              (catalog.${id}.manifest.kind or null) != "app" || hasNative == (catalog.${id}.manifest ? native)
            ) "${id}: native requirements and module.nix must agree";
            if hasNative then
              native
            else if catalog.${id}.manifest ? agent then
              lib.setDefaultModuleLocation (toString data) (import ./integration.nix catalog.${id}.manifest)
            else
              lib.setDefaultModuleLocation (toString data) (import ./render.nix dir);
        }
      ) (builtins.readDir root)
    );
  index = lib.foldl' (
    acc: e: if acc ? ${e.id} then throw "duplicate module: ${e.id}" else acc // { ${e.id} = e.value; }
  ) { } (lib.concatMap entries roots);
in
builtins.seq catalog {
  inherit catalog index;
  imports = lib.attrValues index;
}
