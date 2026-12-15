# Only host socket reach creates a firewall opening. HTTP routers share the
# proxy sockets. A published OCI mapping by itself grants no inbound reach.
{ config, lib, ... }:
let
  inherit (config) fleet;
  inherit (lib) mkOption types;
  fw = config.networking.firewall;
  ssh = config.services.openssh;
  podman = config.virtualisation.podman;
  sockets = lib.attrValues fleet.inboundSockets;
  localInterface = socket: if socket.lanOnly then fleet.lanInterface else null;
  key =
    interface: protocol: port:
    "${if interface == null then "*" else interface}/${protocol}/${toString port}";
  socketKey = socket: key (localInterface socket) socket.proto socket.port;
  # NixOS manages these two integrations itself. Count only the exact
  # effective SSH ports and the interfaces selected by Podman's DNS module.
  native =
    lib.optionals (ssh.enable && ssh.openFirewall) (map (key null "tcp") ssh.ports)
    ++ lib.optionals (podman.enable && podman.dns.openFirewall) (
      lib.concatMap (i: [
        (key i "tcp" 53)
        (key i "udp" 53)
      ]) podman.dns.interfaces
    );
  expected = native ++ map socketKey sockets;
  actualFor =
    interface: rule:
    map (key interface "tcp") rule.allowedTCPPorts
    ++ map (key interface "udp") rule.allowedUDPPorts
    ++ map (r: key interface "tcp" "${toString r.from}-${toString r.to}") rule.allowedTCPPortRanges
    ++ map (r: key interface "udp" "${toString r.from}-${toString r.to}") rule.allowedUDPPortRanges;
  actual = actualFor null fw ++ lib.concatLists (lib.mapAttrsToList actualFor fw.interfaces);
  unexplained =
    lib.subtractLists expected actual ++ map (i: "${i}/trusted") (lib.remove "lo" fw.trustedInterfaces);
  missing = lib.subtractLists actual expected;
  forwarded = lib.filterAttrs (_: entry: entry.openFirewall) fleet.directIngress;
  rules =
    socket:
    let
      opening = {
        ${if socket.proto == "tcp" then "allowedTCPPorts" else "allowedUDPPorts"} = [ socket.port ];
      };
    in
    if socket.lanOnly then { interfaces.${fleet.lanInterface} = opening; } else opening;
in
{
  options.fleet = {
    enforceInbound = mkOption {
      type = types.bool;
      default = false;
      description = "Reject unexplained host firewall ports, ranges or trusted interfaces.";
    };
    inboundSockets = mkOption {
      default = { };
      description = "Host-level socket grants keyed by stable endpoint ID. Home reach retains the host's existing interface scope.";
      type = types.attrsOf (
        types.submodule {
          options = {
            port = mkOption { type = types.port; };
            proto = mkOption {
              type = types.enum [
                "tcp"
                "udp"
              ];
              default = "tcp";
            };
            reach = mkOption {
              type = types.enum [
                "home"
                "port"
              ];
              default = "home";
            };
            lanOnly = mkOption {
              type = types.bool;
              default = false;
            };
          };
        }
      );
    };
  };
  config = {
    fleet.inboundSockets = lib.mapAttrs' (
      id: entry:
      lib.nameValuePair "forward-${id}" {
        inherit (entry) port proto;
        reach = "port";
      }
    ) forwarded;
    networking.firewall = lib.mkMerge (map rules sockets);
    assertions =
      lib.mapAttrsToList (id: socket: {
        assertion =
          (socket.reach == "port")
          == (lib.hasPrefix "forward-" id && builtins.hasAttr (lib.removePrefix "forward-" id) forwarded)
          && !(socket.reach == "port" && socket.lanOnly);
        message = "fleet.inboundSockets.${id}: port reach requires a matching directIngress declaration.";
      }) fleet.inboundSockets
      ++ lib.optionals fleet.enforceInbound [
        {
          assertion = fw.enable;
          message = "Inbound enforcement requires the host firewall.";
        }
        {
          assertion = unexplained == [ ];
          message = "Unexplained firewall openings: ${lib.concatStringsSep ", " unexplained}";
        }
        {
          assertion = missing == [ ];
          message = "Missing firewall openings: ${lib.concatStringsSep ", " missing}";
        }
      ];
  };
}
