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

  # fromJSON silently keeps the last duplicate. Count object separators
  # outside strings and compare with the decoded tree, including nested maps.
  separators = builtins.split ''"([^"\\]|\\.)*"|(:)'' source;
  countKeys =
    v:
    if builtins.isAttrs v then
      lib.length (builtins.attrNames v) + countKeys (builtins.attrValues v)
    else if builtins.isList v then
      lib.foldl' (n: x: n + countKeys x) 0 v
    else
      0;
  doc = keys "root" (
    [
      "managedBy"
      "version"
    ]
    ++ fields
  ) (builtins.addErrorContext "reading site/${file}" (builtins.fromJSON source));
  data =
    # Only the second capture denotes a separator. The final character
    # captured inside a string can also be a colon (e.g. IPv6 ::).
    if lib.count (m: builtins.isList m && builtins.elemAt m 1 == ":") separators != countKeys doc then
      fail "root" "duplicate object key"
    else if doc.managedBy or null != "daedalus" then
      fail "managedBy" "expected daedalus"
    else if !(builtins.isInt (doc.version or null)) || doc.version != 1 then
      fail "version" "expected 1"
    else
      doc;
in
{
  inherit fail keys object;
  field = key: data.${key} or (fail key "missing field");
}
