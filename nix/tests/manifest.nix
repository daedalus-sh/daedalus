{ pkgs }:
let
  inherit (pkgs) lib;
  reader = import ../lib/manifest { inherit lib; };
  pdf = reader.load ../modules/stirling-pdf;
  check =
    c:
    let
      spec = removeAttrs c [
        "valid"
        "invalid"
      ];
    in
    lib.all (reader.accepts spec) c.valid && !lib.any (reader.accepts spec) c.invalid;
  fails = value: !(builtins.tryEval (builtins.deepSeq value true)).success;
  reject = changes: fails (reader.read pdf.id (builtins.toJSON (pdf // changes)));
in
assert import ./package.nix { inherit lib; };
assert import ./vpn-provider.nix { inherit pkgs; };
assert import ./gateway.nix { inherit lib; };
assert import ./catalog.nix { inherit lib; };
assert import ./slot-lifecycle.nix { inherit lib; };
assert import ./service-contracts.nix { inherit lib; };
assert import ./manifest-resolution.nix { inherit lib; };
assert lib.all check (lib.importJSON ../lib/manifest/cases.json);
assert pdf.settings.authGroups.default == [ "admins" ] && pdf.resources.training-data.uid == 0;
assert reject { unknown = true; } && reject { version = 2; } && reject { id = "other"; };
assert reject { runs = { }; } && reject { settings = { }; } && reject { components = { }; };
assert reject {
  services.web = pdf.services.web // {
    port = 0;
  };
};
pkgs.runCommand "manifest-contract" { } "touch $out"
