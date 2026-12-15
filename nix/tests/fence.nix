{ pkgs }:
let
  inherit (import ../platform/lib/fence.nix { inherit pkgs; }) compile mkOwner;
  policy = {
    members = [
      {
        uid = 100;
        internet = true;
      }
      {
        uid = 101;
        peers = [
          {
            address = "10.0.0.2";
            port = 80;
          }
        ];
      }
    ];
    inbound = [
      {
        address = "10.0.0.3";
        port = 8080;
      }
    ];
  };
  rejects = p: !(builtins.tryEval (builtins.deepSeq (compile p) true)).success;
  fixture = mkOwner {
    name = "fixture";
    tenants = [ "client" ];
    inherit policy;
  };
in
assert rejects {
  members = [
    { uid = 0; }
    {
      uid = 0;
      internet = true;
    }
  ];
};
assert rejects { members = [ { uid = 65536; } ]; };
assert rejects (
  policy
  // {
    inbound = [
      {
        address = "invalid";
        port = 80;
      }
    ];
  }
);
assert rejects (
  policy
  // {
    inbound = [
      {
        address = "10.0.0.1";
        port = 0;
      }
    ];
  }
);
assert fixture.tenantService.bindsTo == [ "podman-fixture.service" ];
pkgs.runCommand "namespace-fence" { } ''
  test -x ${pkgs.lib.getExe fixture.load}
  grep -F 'meta skuid 100 meta nfproto ipv4 jump outside' ${fixture.rules}
  grep -F 'meta skuid 101 ip daddr 10.0.0.2 tcp dport 80 accept' ${fixture.rules}
  touch "$out"
''
