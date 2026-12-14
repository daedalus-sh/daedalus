# A lock entry always names a complete container image or build base.
{ lib }:
source:
let
  inherit
    (import ./managed-json.nix { inherit lib; } {
      inherit source;
      file = "images.lock.json";
      fields = [ "images" ];
    })
    fail
    keys
    object
    field
    ;
  read =
    id: raw:
    let
      path = "images.${id}";
      pin = keys path [ "repository" "tag" "digest" ] raw;
      checked =
        name: pattern:
        let
          value = pin.${name} or null;
        in
        if builtins.isString value && builtins.match pattern value != null then
          value
        else
          fail "${path}.${name}" "invalid or missing value";
      repo = checked "repository" "[a-z0-9][a-z0-9._/-]*(:[0-9]+/[a-z0-9._/-]+)?";
      tag = checked "tag" "[a-zA-Z0-9_][a-zA-Z0-9_.-]{0,127}";
      digest = checked "digest" "sha256:[0-9a-f]{64}";
    in
    if builtins.match "[a-zA-Z0-9][a-zA-Z0-9_.-]*" id == null then
      fail path "invalid pin ID"
    else
      "${repo}:${tag}@${digest}";
  pins = lib.mapAttrs read (object "images" (field "images"));
in
builtins.deepSeq pins pins
