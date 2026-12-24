# Where a folder of the plan is on this computer: at the place recorded for
# it, or in the Daedalus folder. The other computers answer the same in
# agent/plan/src/places.rs (one list of cases: nix/tests/places.json).
{ lib }:
{ root, places }:
app: name:
{ kind, owner, ... }:
let
  parts = lib.splitString "/" name;
  own = lib.head parts;
  recorded = who: places.${who}.${own} or null;
  person = lib.hasPrefix "person:" owner;
  place =
    if recorded app != null then
      recorded app
    else if person then
      throw "${app}: nobody has said where ${lib.removePrefix "person:" owner}'s folder is on this computer. Set fleet.places.${app}.${own}.at."
    else if recorded owner != null then
      recorded owner
    else
      { at = "${root}/${if kind == "cache" then "cache" else "apps"}/${owner}/${own}"; };
in
{
  path = lib.concatStringsSep "/" ([ place.at ] ++ lib.tail parts);
  disk = place.disk or null;
}
