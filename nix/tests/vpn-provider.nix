{ pkgs }:
let
  inherit (pkgs) lib;
  ids = map (i: "vpn-${toString i}") (lib.range 1 10);
  rows = lib.genAttrs ids (id: {
    vault = id;
    keyExpiry = "2028-02-29";
    reminderDates = [ "2028-02-22" ];
  });
  provider = import ../providers/vpn {
    inherit pkgs lib;
    mkRootlessContainer = lib.id;
    config.fleet = {
      site.moduleVault = "/fixture";
      vpnEgress = lib.genAttrs ids (_: {
        bridged = true;
      });
      allocations = {
        exits = rows;
        bindings = { };
        tcp = _: throw "unexpected host binding";
      };
    };
  };
  profile = id: {
    authConfig = "/fixture/policy";
    stateRoot = "/state/${id}";
    subject = id;
    runbookPath = "/fixture/runbook";
  };
  check =
    id:
    let
      plan = provider.exit id { profile = profile id; };
      instance = lib.last plan.contents;
      runs = instance.virtualisation.oci-containers.containers;
    in
    runs.${id}.ports == [ ]
    && runs."${id}-exporter".join == id
    && instance.sops.secrets."${id}-wg0".sopsFile == "/fixture/${id}/wg0.conf.sops";
in
assert lib.all check ids;
assert
  !(builtins.tryEval (
    provider.exit "vpn-1" {
      profile = (profile "vpn-1") // {
        ports = [ "8080:8080" ];
      };
    }
  )).success;
true
