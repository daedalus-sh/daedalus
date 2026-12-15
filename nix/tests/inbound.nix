# Evaluate the real NixOS firewall options, including their merging rules.
{
  pkgs,
  nixpkgs,
  system,
}:
let
  inherit (pkgs) lib;
  host = nixpkgs.lib.nixosSystem {
    inherit system;
    modules = [
      ../platform/inbound.nix
      (_: {
        options.fleet = {
          lanInterface = lib.mkOption { default = "lan0"; };
          directIngress = lib.mkOption { type = lib.types.attrs; };
        };
        config = {
          system.stateVersion = "25.11";
          fleet.enforceInbound = true;
          fleet.directIngress = {
            game = {
              proto = "udp";
              port = 17000;
              openFirewall = true;
            };
            annotation = {
              proto = "tcp";
              port = 17001;
              openFirewall = false;
            };
          };
          fleet.inboundSockets.local = {
            port = 17002;
            lanOnly = true;
          };
        };
      })
    ];
  };
  fw = host.config.networking.firewall;
  # Force only this module's assertions. A fixture needs no boot disk.
  check =
    c:
    (import ../platform/inbound.nix {
      inherit lib;
      inherit (c) config;
    }).config.assertions;
  bad = host.extendModules {
    modules = [
      {
        networking.firewall = {
          allowedTCPPorts = [ 17002 ];
          interfaces.other.allowedUDPPorts = [ 17000 ];
          allowedUDPPortRanges = [
            {
              from = 20000;
              to = 20001;
            }
          ];
          trustedInterfaces = [ "extra" ];
        };
        fleet.inboundSockets.unknown = {
          reach = "port";
          port = 17004;
        };
      }
    ];
  };
  failures = lib.concatMapStringsSep " " (a: a.message) (lib.filter (a: !a.assertion) (check bad));
in
assert lib.all (a: a.assertion) (check host);
assert fw.allowedUDPPorts == [ 17000 ];
assert fw.allowedTCPPorts == [ ];
assert fw.interfaces.lan0.allowedTCPPorts == [ 17002 ];
assert lib.all (word: lib.hasInfix word failures) [
  "*/tcp/17002"
  "other/udp/17000"
  "*/udp/20000-20001"
  "extra/trusted"
  "unknown"
];
pkgs.runCommand "inbound-sockets" { } "touch $out"
