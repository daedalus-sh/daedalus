# A package is a preview over existing switches. User choices and active
# consumers outside this package take priority over group defaults.
{ lib }:
{
  members,
  current,
  enable,
  explicit ? { },
  requiredBy ? { },
}:
let
  requested = lib.genAttrs members (id: explicit.${id} or enable);
  retained = lib.filterAttrs (
    id: users: users != [ ] && requested ? ${id} && !requested.${id}
  ) requiredBy;
  conflicts = lib.filterAttrs (id: _: explicit ? ${id}) retained;
  changes = lib.filterAttrs (id: value: current.${id} != value) (
    requested // lib.mapAttrs (_: _: true) retained
  );
in
assert lib.assertMsg (members == lib.unique members) "duplicate package member";
assert lib.assertMsg (lib.all (id: current ? ${id}) members) "unknown package member";
assert lib.assertMsg (lib.all (id: builtins.elem id members) (
  lib.attrNames explicit
)) "choice outside package";
assert lib.assertMsg (
  conflicts == { }
) "required by ${lib.concatStringsSep ", " (lib.flatten (lib.attrValues conflicts))}";
{
  inherit changes retained;
  selected = current // changes;
}
