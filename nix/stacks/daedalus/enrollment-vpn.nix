# enrollment-vpn — the tunnel a joining machine or phone gets, on a box that
# runs wg-easy. Part of the daedalus stack, on when both modules are.
#
# The broker (`daedalus-vpn`, the edge build under a uid of its own) is the
# only holder of wg-easy's API login. It sits on `wg-easy-api` with wg-easy
# alone and answers the controller over a socket.
#
# wg-easy itself runs with assets/device-keys.mjs loaded ahead of it: a device
# keeps its private key and hands over the public one, and its peer reaches the
# controller's link and the session host or HTTPS, nothing else. The loader
# patches the bundle of the wg-easy release it was written against (15.5) and
# checks each file's hash: beside any other release wg-easy does not start.
# That is on purpose, an unpatched one would confine no device; so moving the
# host's wg-easy pin takes a reviewed loader here first.
{
  config,
  lib,
  pkgs,
  mkSecretRender,
  mkRootlessContainer,
  hostUid,
  ...
}:

let
  cfg = config.fleet.daedalus;
  uid = cfg.adapterUids.vpn;
  host = hostUid uid;
  ipc = "/run/daedalus-vpn-ipc";
  binding = "/run/daedalus-vpn-binding";
  link = "${config.fleet.lanIp}:${toString cfg.controllerPort}";
  edge = cfg.edgeAdapter;
  login = config.sops.secrets."wg-easy-env".path;
in

{
  config = lib.mkIf (config.fleet.modules.daedalus.enable && config.fleet.modules.wg-easy.enable) {
    assertions = [
      {
        assertion =
          cfg.controllerPort != 443
          && cfg.sessionHost.port != 443
          && cfg.controllerPort != cfg.sessionHost.port
          && config.fleet.podman.hostAlias != config.fleet.lanIp
          && config.fleet.inboundSockets.traefik-https.port == 443;
        message = "Device VPN access needs distinct link, session and bridge HTTPS ports.";
      }
    ];
    systemd.tmpfiles.rules = [
      "d ${ipc} 0770 ${config.fleet.operator.user} ${toString host} -"
    ];
    fleet.networkRuns.daedalus-vpn.attachments = [ "wg-easy-api" ];
    fleet.manualPins.daedalus-edge.containers = [ "daedalus-vpn" ];
    fleet.logStacks.daedalus = [ "daedalus-vpn" ];
    fleet.daedalus.viewer.units = [ "daedalus-vpn-key" ];
    fleet.monitoredJobs.daedalus-vpn-key = { };
    # The operator already owns this rootless container. Ask its fixed
    # executable for a verdict. No host-side process reads the credential.
    fleet.census.checks.enrollment-vpn = {
      description = "The enrollment broker reaches the patched VPN provider with its firewall enabled";
      command =
        config.fleet.census.mkCheck "enrollment-vpn"
          [
            pkgs.util-linux
            pkgs.coreutils
            pkgs.podman
          ]
          {
            OPERATOR = config.fleet.operator.user;
            RUNTIME_DIR = config.fleet.operator.runtimeDir;
            EDGE = lib.getExe edge.package;
          }
          ./assets/census-enrollment-vpn.sh;
    };
    virtualisation.oci-containers.containers = {
      wg-easy = {
        volumes = lib.mkAfter [ "${./assets/device-keys.mjs}:/device-keys.mjs:ro" ];
        environment = {
          NODE_OPTIONS = lib.mkDefault "--import=/device-keys.mjs";
          DAEDALUS_PEER_TARGET = config.fleet.lanIp;
          DAEDALUS_PEER_ALIAS = config.fleet.podman.hostAlias;
          DAEDALUS_PEER_LINK = toString cfg.controllerPort;
          DAEDALUS_PEER_SESSION = toString cfg.sessionHost.port;
        };
      };
      daedalus-vpn = mkRootlessContainer {
        inherit (edge) image imageStream;
        user = "${toString uid}:${toString uid}";
        cmd = [ "--vpn-broker" ];
        environment = {
          CONTROLLER_UID = "0";
          VPN_LINK = link;
          VPN_HOST_ALIAS = config.fleet.podman.hostAlias;
          VPN_SESSION_PORT = toString cfg.sessionHost.port;
        };
        volumes = [
          "${ipc}:/run/queries:rw"
          "${binding}:/run/binding:ro"
        ];
        extraOptions = edge.options "--check-vpn";
      };
    };
    systemd.services = {
      daedalus-vpn-key = mkSecretRender {
        description = "Render the enrollment VPN broker credential";
        prep = ''
          USERNAME=$(grep -m1 '^INIT_USERNAME=' ${login} | cut -d= -f2-)
          PASSWORD=$(grep -m1 '^INIT_PASSWORD=' ${login} | cut -d= -f2-)
          test -n "$USERNAME" && test -n "$PASSWORD" || exit 1
          BASIC=$(printf '%s:%s' "$USERNAME" "$PASSWORD" | base64 -w0)
        '';
        content = "$BASIC";
        owner = host;
        group = host;
        gates = [ "podman-daedalus-vpn.service" ];
        dir = binding;
        file = "${binding}/basic";
      };
      podman-daedalus-vpn = {
        requires = [ "daedalus-vpn-key.service" ];
        after = [
          "daedalus-vpn-key.service"
          "podman-wg-easy.service"
        ];
      };
      daedalus-controller.environment = {
        DAEDALUS_VPN_SOCKET = "${ipc}/vpn.sock";
        DAEDALUS_VPN_UID = toString host;
        DAEDALUS_VPN_LINK = link;
      };
    };
    sops.secrets."wg-easy-env".restartUnits = [ "podman-daedalus-vpn.service" ];
  };
}
