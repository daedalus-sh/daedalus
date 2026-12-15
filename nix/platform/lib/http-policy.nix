# Resolve explicit site choices against capabilities declared in code.
# The old web editor still owns reach when it supplied a non-null value.
{ lib }:
{
  entries,
  overrides,
  legacy ? { },
}:
let
  fail = id: why: throw "site/network.json overrides.http.${id}: ${why}";
  unknown = builtins.removeAttrs overrides (builtins.attrNames entries);
  resolve =
    id: row:
    let
      caps = entries.${id};
      previous = legacy.${id}.public or null;
      reach = if previous != null then (if previous then "public" else "home") else row.reach or null;
      signIn = row.signIn or null;
      own = builtins.elem signIn [
        "own"
        "none"
      ];
    in
    if
      !builtins.isAttrs row
      || row == { }
      ||
        builtins.removeAttrs row [
          "reach"
          "signIn"
        ] != { }
    then
      fail id "expected reach or signIn"
    else if
      row ? reach
      && !(builtins.elem row.reach [
        "home"
        "public"
      ])
    then
      fail id "unknown reach"
    else if row ? signIn && !own && signIn != "box" then
      fail id "unknown sign-in"
    else if !caps.enabled then
      fail id "this service does not accept site overrides"
    else if ((row.reach or null) == "public" || reach == "public") && !caps.allowPublic then
      fail id "public access unavailable"
    else if own && !caps.ownLogin then
      fail id "native login is not enabled"
    else if signIn == "box" && !caps.boxLogin then
      fail id "box sign-in unavailable"
    else if signIn == null && !caps.ownLogin && !caps.gated then
      fail id "a login is required"
    else
      {
        inherit reach signIn;
        reachSource =
          if previous != null then
            "site"
          else if row ? reach then
            "network"
          else
            "module";
      };
  result = lib.mapAttrs resolve overrides;
in
if !builtins.isAttrs overrides then
  fail "root" "expected an object"
else if unknown != { } then
  fail (builtins.head (builtins.attrNames unknown)) "unknown web app"
else
  builtins.deepSeq result result
