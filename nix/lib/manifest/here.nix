# Where an app's folders are on this computer. `placeOf` takes a folder of the
# plan; `appFolder` a folder's name (or a part of it) as the manifest says it,
# for a module with its own code.
{ lib, fleet }:
let
  inherit (import ./folders.nix { inherit lib; }) folders ownName;
  placeOf = import ../plan/places.nix { inherit lib; } {
    root = fleet.stateRoot;
    places = lib.mapAttrs (_: lib.filterAttrs (_: p: p.at != null)) fleet.places;
  };
in
{
  inherit placeOf;
  appFolder =
    id: name:
    let
      own = ownName name;
      said =
        (folders fleet.moduleDefinitions.${id}).${own} or (throw "${id}: module.json has no folder ${own}");
      chosen = fleet.places.${id}.${own}.owner or null;
    in
    (placeOf id name {
      inherit (said) kind;
      owner = if chosen != null then chosen else said.owner or id;
    }).path;
}
