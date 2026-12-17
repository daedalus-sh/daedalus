{ pkgs }:
let
  inherit (pkgs) lib;
  reader = import ../lib/manifest { inherit lib; };
  pdf = reader.load ../modules/stirling-pdf;
  game = reader.load ../modules/factorio;
  speed = reader.load ../modules/myspeed;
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
assert fails (
  reader.read "myspeed" (
    builtins.toJSON {
      inherit (speed)
        version
        id
        kind
        name
        icon
        ;
    }
  )
);
assert reader.unsupported [ ] pdf == [ ];
assert
  reader.unsupported [ ] game == [
    "credentials"
    "game"
  ];
assert reader.unsupported [ "game" "credentials" ] game == [ ];
assert fails (
  reader.read game.id (
    builtins.toJSON (lib.recursiveUpdate game { native.requires.unknown = "unsupported"; })
  )
);
assert reject {
  resources = pdf.resources // {
    unowned = {
      uid = 0;
      target = "/unowned";
    };
  };
};
assert reject { services.web = removeAttrs pdf.services.web [ "healthPath" ]; };
assert reject {
  services.web = pdf.services.web // {
    reach = "public";
  };
};
assert reject {
  services.web = pdf.services.web // {
    unauthenticatedGet = "/a`";
  };
};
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
# A declared read names a binding and a fixed GET path, never a URL or a method.
assert (reader.read pdf.id (builtins.toJSON pdf)).reads.status.binding == "web:stirling-pdf";
assert lib.all (r: reject { reads.status = pdf.reads.status // r; }) [
  { binding = "https://stirling.example"; }
  { binding = "host:0"; }
  { path = "/api/../admin"; }
  { path = "api/v1/info/status"; }
  { slot = "stirling key"; }
  { fields = [ ]; }
  { method = "POST"; }
  { operation = "home.tools.stirling"; }
];
assert reject { reads.status = removeAttrs pdf.reads.status [ "path" ]; };
pkgs.runCommand "manifest-contract" { } "touch $out"
