{ lib }:
source:
let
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
  doc = builtins.fromJSON source;
in
if lib.count (m: builtins.isList m && builtins.elemAt m 1 == ":") separators != countKeys doc then
  throw "duplicate object key"
else
  doc
