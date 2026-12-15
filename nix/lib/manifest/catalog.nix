# Read definitions independently of selection. Native implementations retain
# their evaluated runs and resources in moduleInventory.
{ lib }:
roots:
let
  reader = import ./. { inherit lib; };
  scan =
    root:
    lib.concatLists (
      lib.mapAttrsToList (
        id: kind:
        let
          dir = root + "/${id}";
        in
        lib.optional (kind == "directory" && builtins.pathExists (dir + "/module.json")) {
          inherit id dir;
          manifest = reader.load dir;
        }
      ) (builtins.readDir root)
    );
  add =
    index: entry:
    if index ? ${entry.id} then
      throw "duplicate module: ${entry.id}"
    else
      builtins.deepSeq entry.manifest (index // { ${entry.id} = entry; });
in
lib.foldl' add { } (lib.concatMap scan roots)
