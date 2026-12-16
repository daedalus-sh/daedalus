{ pkgs }:
let
  inherit (pkgs) lib;
  net = import ../platform/lib/network-groups.nix { inherit lib; };
  plain = {
    namespaceKind = null;
    join = null;
    extraOptions = [ ];
    networks = [ ];
    ports = [ ];
    dependsOn = [ ];
  };
  owner = plain // {
    namespaceKind = "pod";
  };
  join =
    name:
    plain
    // {
      join = name;
      dependsOn = [ name ];
      extraOptions = [ (net.flag name) ];
    };
  member = join "shared";
  valid = entries: lib.all (check: check.assertion) (net.resolve entries).assertions;
  sample = {
    shared = owner;
    exit = plain // {
      namespaceKind = "vpn";
    };
    first = member;
    second = member // {
      dependsOn = [
        "shared"
        "first"
      ];
    };
    worker = join "exit";
    separate = plain;
  };
  exits = {
    test = {
      container = "exit";
      exporter = "worker";
      controlPort = 9000;
    };
  };
  declared = sample // {
    exit = sample.exit // {
      ports = [ "9000:8000" ];
    };
  };
  inherit ((net.resolve declared)) groups;
  record = id: net.attach groups declared id { };
  mode =
    attachments: attrs:
    lib.all (x: x.assertion) (net.validateModes { job = attachments; } { job = plain // attrs; });
  offline = {
    networkVariant = "offline";
    extraOptions = [ "--network=none" ];
  };
  hostJob = {
    networkVariant = "hostDiscovery";
    extraOptions = [ "--network=host" ];
  };
  privateExit =
    ports: attrs:
    lib.all (x: x.assertion) (
      net.validateExits groups
        (
          sample
          // {
            exit = sample.exit // {
              inherit ports;
            };
          }
        )
        {
          test =
            exits.test
            // {
              bridged = true;
              controlPort = null;
            }
            // attrs;
        }
    );
  validExits = entries: lib.all (x: x.assertion) (net.validateExits groups declared entries);
in
assert mode [ ] offline;
assert !(mode [ "public" ] offline);
assert !(mode [ ] (offline // { ports = [ "80:80" ]; }));
assert !(mode [ ] (offline // { extraOptions = [ ]; }));
assert mode [ ] hostJob;
assert !(mode [ "shared" ] hostJob);
assert !(mode [ ] (hostJob // { ports = [ "8080:80" ]; }));
assert mode [ "app:alias=server" ] { extraOptions = [ "--network=app-net:alias=server" ]; };
assert
  !(mode [ "shared" ] {
    networkVariant = "preserveClientAddress";
    extraOptions = [ "--network=shared-net" ];
  });
assert !(mode [ ] { extraOptions = [ "--net=host" ]; });
assert
  !(mode [ ] {
    extraOptions = [
      "--network"
      "none"
    ];
  });
assert !(mode [ ] { networks = [ "host" ]; });
assert
  !(mode [ "a" ] {
    extraOptions = [
      "--network=a-net"
      "--network=b-net"
    ];
  });
assert !(mode [ "intercept" ] member);
assert privateExit [ ] { proxyPorts = [ 3000 ]; };
assert privateExit [ "9500:3000/tcp" ] { };
assert !(privateExit [ ] { bridged = false; });
assert
  !(privateExit [ ] {
    proxyPorts = [
      3000
      3000
    ];
  });
assert !(privateExit [ ] { proxyPorts = [ 8000 ]; });
assert lib.all (p: !(privateExit [ p ] { })) [
  "9100:8000"
  "9101:8001/tcp"
  "9000-9002:7999-8001"
  "8000"
];
assert validExits exits;
assert !(validExits { });
assert !(validExits (exits // { duplicate = exits.test; }));
assert
  !(validExits {
    test = exits.test // {
      exporter = "first";
    };
  });
assert
  !(validExits {
    test = exits.test // {
      controlPort = 9001;
    };
  });
assert (record "worker").outbound.exit == "exit";
assert (record "exit").owns.tenants == [ "worker" ];
assert (record "first").outbound == null;
assert valid { };
assert valid sample;
assert
  (net.resolve sample).groups == {
    shared = {
      owner = "shared";
      kind = "pod";
      tenants = [
        "first"
        "second"
      ];
    };
    exit = {
      owner = "exit";
      kind = "vpn";
      tenants = [ "worker" ];
    };
  };
assert lib.all (entries: !valid entries) [
  { alone = member; }
  {
    shared = plain;
    tenant = member;
  }
  {
    shared = member // {
      namespaceKind = "pod";
    };
  }
  {
    a = (join "b") // {
      namespaceKind = "pod";
    };
    b = (join "a") // {
      namespaceKind = "vpn";
    };
  }
  {
    shared = owner;
    tenant = member // {
      extraOptions = member.extraOptions ++ [ "--network=bridge" ];
    };
  }
  {
    shared = owner;
    tenant = member // {
      networks = [ "other" ];
    };
  }
  {
    shared = owner;
    tenant = member // {
      ports = [ "80:80" ];
    };
  }
  {
    shared = owner;
    tenant = member // {
      dependsOn = [ ];
    };
  }
  {
    shared = owner;
    tenant = member // {
      join = null;
    };
  }
  {
    shared = owner;
    tenant = member // {
      extraOptions = [ (net.flag "other") ];
    };
  }
];
pkgs.writeText "network-groups-checked" "ok"
