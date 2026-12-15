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
  doc =
    allocations:
    read (
      builtins.toJSON {
        inherit allocations;
        managedBy = "daedalus";
        version = 1;
        exits = { };
        overrides = { };
      }
    );
in
assert rejects (
  read ''{"managedBy":"daedalus","version":1,"allocations":{},"allocations":{},"exits":{},"overrides":{}}''
);
assert (doc scoped).hostPort "web" "tcp" 0 == 8080;
assert rejects ((doc scoped).hostPort "udp" "tcp" 0);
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
