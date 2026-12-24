{ pkgs }:
let
  inherit (import ../platform/lib/allocations.nix { inherit (pkgs) lib; })
    validate
    propose
    transition
    read
    ;
  rejects = x: !(builtins.tryEval (builtins.deepSeq x true)).success;
  bad = ledger: rejects (validate ledger);
  one = {
    port = 8080;
  };
  two = {
    port = 8081;
  };
  first = propose { } "web" [
    one
    two
  ];
  next = propose first "api" [
    one
    two
  ];
  retired = transition next next (
    next
    // {
      web = one // {
        retired = true;
      };
    }
  );
  lan = {
    subnet = "10.0.0.0/23";
  };
  peer = {
    bridge = "lan";
    address = "10.0.1.2";
  };
  v6 = {
    subnet = "2001:db8::/63";
  };
  scoped = {
    inherit lan peer v6;
    web = one;
    udp = one // {
      protocol = "udp";
    };
    remote = one // {
      node = "other";
    };
    container = one // {
      namespace = "pod";
    };
    ipv6 = one // {
      address = "::";
    };
    loopback = two // {
      address = "127.0.0.1";
    };
    specific = two // {
      address = "10.0.1.2";
    };
    v6peer = {
      bridge = "v6";
      address = "2001:db8:0:1::3";
    };
  };
  doc = withExits { };
  withExits =
    exits: allocations:
    read (
      builtins.toJSON {
        inherit allocations;
        managedBy = "daedalus";
        version = 1;
        inherit exits;
        overrides = { };
      }
    );
  sample = {
    vault = "third";
    keyExpiry = "2028-02-29";
    reminderDates = [ "2028-02-22" ];
  };
  site =
    withExits
      {
        first = sample // {
          vault = "first";
        };
        second = sample // {
          vault = "second";
        };
        third = sample;
      }
      {
        "third.control".port = 8100;
        "third.exporter".port = 8101;
      };
  withLedger =
    ledger: bridged:
    let
      inherit
        (import ../platform/lib/gluetun-lib.nix {
          inherit pkgs;
          inherit (pkgs) lib;
          mkRootlessContainer = x: x;
          config.fleet = {
            allocations = ledger;
            vpnEgress.third = { inherit bridged; };
            site.moduleVault = "/fixture";
          };
        })
        mkSiteExit
        ;
    in
    mkSiteExit "third" {
      authConfig = "/fixture/policy";
      stateRoot = "/state/third";
      subject = "Third";
      runbookPath = "/fixture/runbook";
      ports = [ ];
    };
  fixture = withLedger site;
  privateOnly = withLedger (
    site
    // {
      bindings = { };
      tcp = _: throw "private management must not allocate host ports";
    }
  ) true;
  instance = fixture false;
  target =
    bridged: builtins.head (builtins.head (fixture bridged).fleet.prometheusScrapes).static_configs;
  containers = instance.virtualisation.oci-containers.containers;
  invalidExit = changes: rejects (withExits { third = sample // changes; } { });
in
assert
  containers.third.ports == [
    "8100:8000"
    "8101:8001"
  ];
assert (fixture true).virtualisation.oci-containers.containers.third.ports == [ ];
assert (fixture true).fleet.vpnEgress.third.controlPort == null;
assert privateOnly.virtualisation.oci-containers.containers.third.ports == [ ];
assert privateOnly.fleet.vpnEgress.third.controlPort == null;
assert
  (builtins.head (builtins.head privateOnly.fleet.prometheusScrapes).static_configs).labels.instance
  == "third:8001";
assert target false == { targets = [ "host.containers.internal:8101" ]; };
assert
  target true == {
    targets = [ "third:8001" ];
    labels.instance = "host.containers.internal:8101";
  };
assert containers.third-exporter.join == "third";
assert !(containers.third.environment ? FIREWALL_OUTBOUND_SUBNETS);
assert instance.sops.secrets.third-wg0.sopsFile == "/fixture/third/wg0.conf.sops";
assert instance.fleet.vpnEgress.third.keyExpiry == sample.keyExpiry;
assert
  instance.systemd.timers.third-wg-expiry-reminder.timerConfig.OnCalendar == sample.reminderDates;
assert rejects (
  withExits {
    a = sample;
    b = sample;
  } { }
);
assert rejects (withExits { "a-exporter" = sample; } { });
assert invalidExit { vault = "../test"; };
assert invalidExit { environment = { }; };
assert invalidExit { reminderDates = [ sample.keyExpiry ]; };
assert invalidExit { keyExpiry = "2027-02-29"; };
assert rejects (
  read ''{"managedBy":"daedalus","version":1,"allocations":{},"allocations":{},"exits":{},"overrides":{}}''
);
assert (doc scoped).hostPort "web" "tcp" 0 == 8080;
assert rejects ((doc scoped).hostPort "udp" "tcp" 0);
# An ID nobody reserved takes the catalog's value, unless something else has it.
assert (doc scoped).subnet "new" "10.99.0.0/24" == "10.99.0.0/24";
assert rejects ((doc scoped).subnet "new" scoped.lan.subnet);
assert rejects ((doc scoped).subnet "new" null);
assert (doc scoped).hostPort "new" "tcp" 9999 == 9999;
assert rejects ((doc scoped).hostPort "new" "tcp" 8080);
assert
  next == {
    api = two;
    web = one;
  };
assert
  propose next "web" [
    two
    one
  ] == next;
assert rejects (transition first next (first // { other = two; }));
assert rejects (transition next next first);
assert rejects (transition first first { web = two; });
assert rejects (transition retired retired next);
assert rejects (
  propose retired "new" [
    one
    two
  ]
);
assert rejects (propose retired "web" [ one ]);
assert bad (scoped // { busy = two; });
assert bad (scoped // { vpn.subnet = "10.0.1.128/25"; });
assert bad (scoped // { vpn.subnet = "2001:db8:0:1::/64"; });
assert bad (scoped // { other = peer; });
assert bad (
  scoped
  // {
    other = peer // {
      address = "10.0.0.1";
    };
  }
);
assert bad (
  scoped
  // {
    other = peer // {
      address = "10.0.1.255";
    };
  }
);
assert bad (
  scoped
  // {
    other = peer // {
      address = "2001:db8::2";
    };
  }
);
assert bad (
  scoped
  // {
    other = peer // {
      node = "other";
    };
  }
);
assert bad { invalid.subnet = "10.0.0.1/24"; };
assert bad { invalid.port = 65536; };
assert bad {
  invalid = {
    port = 10;
    protocol = "other";
  };
};
assert bad {
  invalid = {
    port = 10;
    unexpected = true;
  };
};
pkgs.runCommand "network-allocations" { } "touch $out"
