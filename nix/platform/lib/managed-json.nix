{ lib }:
{
  source,
  file,
  fields,
}:
let
  fail = path: why: throw "site/${file} ${path}: ${why}";
  object = path: value: if builtins.isAttrs value then value else fail path "expected an object";
  keys =
    path: allowed: value:
    let
      extra = builtins.attrNames (removeAttrs (object path value) allowed);
    in
    if extra == [ ] then value else fail "${path}.${builtins.head extra}" "unknown field";

  doc =
    keys "root"
      (
        [
          "managedBy"
          "version"
        ]
        ++ fields
      )
      (
        builtins.addErrorContext "reading site/${file}" (import ./unique-json.nix { inherit lib; } source)
      );
  data =
    if doc.managedBy or null != "daedalus" then
      fail "managedBy" "expected daedalus"
    else if !(builtins.isInt (doc.version or null)) || doc.version != 1 then
      fail "version" "expected 1"
    else
      doc;
in
{
  inherit fail keys object;
  field = key: data.${key} or (fail key "missing field");
  optional = key: data.${key} or null;
}
