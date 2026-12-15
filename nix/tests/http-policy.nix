{ pkgs }:
let
  policy = import ../platform/lib/http-policy.nix { inherit (pkgs) lib; };
  native = {
    enabled = true;
    gated = false;
    ownLogin = true;
    boxLogin = false;
    allowPublic = false;
  };
  entries = {
    inherit native;
    fixed.enabled = false;
    web = {
      enabled = true;
      gated = true;
      ownLogin = false;
      boxLogin = true;
      allowPublic = true;
    };
    unguarded = native // {
      ownLogin = false;
    };
  };
  run = overrides: policy { inherit entries overrides; };
  invalid = overrides: !(builtins.tryEval (run overrides)).success;
  legacy = policy {
    inherit entries;
    overrides.web.reach = "public";
    legacy.web.public = false;
  };
in
assert legacy.web.reach == "home" && legacy.web.reachSource == "site";
assert (run { }).web or null == null;
assert (run { web.reach = "public"; }).web.reachSource == "network";
assert (run { native.signIn = "own"; }).native.reach == null;
assert (run { web.signIn = "box"; }).web.signIn == "box";
assert invalid { web.signIn = "none"; };
assert invalid { web.signIn = "own"; };
assert invalid { web.reach = null; };
assert invalid { web.signIn = null; };
assert invalid { web.reach = "remote"; };
assert invalid { web.unknown = true; };
assert invalid { web = { }; };
assert invalid { native.signIn = "box"; };
assert invalid { native.reach = "public"; };
assert invalid { unguarded.reach = "home"; };
assert invalid { fixed.reach = "home"; };
assert invalid { missing.reach = "home"; };
assert invalid [ ];
pkgs.runCommand "http-policy" { } "touch $out"
