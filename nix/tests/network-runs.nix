{ pkgs }:
let
  inherit (pkgs) lib;
  runs = import ../platform/lib/network-runs.nix { inherit lib; };
  evaluate =
    value:
    runs.resolve
      (lib.evalModules {
        modules = [
          {
            options.runs = lib.mkOption { inherit (runs) type; };
            config.runs = value;
          }
        ];
      }).config.runs;
  ok = plan: lib.all (x: x.assertion) plan.assertions;
  services = {
    db = {
      attachments = [ "private:alias=data" ];
      endpoints.sql = {
        bridge = "private";
        protocol = "tcp";
        port = 5432;
      };
      endpoints.stats = {
        bridge = "private";
        protocol = "udp";
        port = 9090;
      };
    };
    # A transient job has a stable run declaration even between starts.
    backup = {
      attachments = [
        "logs"
        "private:ip=10.0.0.7"
      ];
      priority = [
        "private"
        "disabled"
        "logs"
      ];
      peers.source = {
        run = "db";
        endpoint = "sql";
      };
      peers.metrics = {
        run = "db";
        endpoint = "stats";
      };
      peers.cache = {
        run = "disabled";
        endpoint = "cache";
        optional = true;
      };
    };
  };
  plan = evaluate services;
  inherit (plan.records) backup;
  change = override: evaluate (lib.recursiveUpdate services override);
in
assert ok plan;
assert
  builtins.attrNames plan.records == [
    "backup"
    "db"
  ];
assert
  backup.attachments == [
    "private:ip=10.0.0.7"
    "logs"
  ];
assert backup.peers.source.address.port == 5432;
assert backup.peers.metrics.address.protocol == "udp";
assert backup.peers.cache.reason == "missing run" && backup.peers.cache.address == null;
assert
  !(ok (evaluate {
    inherit (services) backup;
  }));
assert
  !(ok (change {
    backup.peers.source.endpoint = "other";
  }));
assert
  !(ok (change {
    backup.attachments = [ "logs" ];
  }));
assert
  !(ok (change {
    backup.attachments = [
      "private"
      "private:alias=data"
    ];
  }));
assert
  !(ok (change {
    backup.priority = [ "private" ];
  }));
assert
  !(ok (change {
    db.attachments = [ ];
  }));
pkgs.writeText "network-runs-checked" "ok"
