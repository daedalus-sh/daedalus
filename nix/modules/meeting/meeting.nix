# meeting — where two computers find each other by a short code, and the relay
# for two that no direct path joins (README.md beside this file). The program
# is agent/meet, its wire format agent/core/src/meeting/SPEC.md.
#
# Off by default. Computers and phones join a home by a code where it is on.
#
# Open to the internet when `exposeRemotely` is on, with no sign-in: a caller
# shows a pass signed by a home in `homes`, or knows a room. What holds it in:
# a bridge with the proxy alone (`isolated`), the proxy's proof on every
# request, no capability, a read-only root, no volume, no secret of its own.
#
# The host brings:
#   fleet.modules.meeting.enable   the switch (default off)
#   fleet.modules.meeting.homes    whose computers it serves (default nobody)
#   fleet.modules.meeting.roomsForAll  any other home may add its phones and
#                                  computers by a code (default off)

{
  config,
  lib,
  pkgs,
  mkRootlessContainer,
  ...
}:

let
  cfg = config.fleet.modules.meeting;
  port = 8791;
  metricsPort = 9100;
  uid = 2018;
  monitoring = config.fleet.modules.monitoring.enable;
  meet = pkgs.callPackage ../../pkgs/meet.nix { };

  settings = (pkgs.formats.json { }).generate "meet.json" (
    {
      listen = "0.0.0.0:${toString port}";
      url = "https://${config.fleet.webApps.meeting.hostname}";
      inherit (cfg) homes;
      rooms_for_all = cfg.roomsForAll;
      # Through the tunnel every caller has the tunnel's address, and
      # Cloudflare names the real one; at home the proxy does.
      address_header = if cfg.exposeRemotely then "CF-Connecting-IP" else "X-Real-Ip";
      line_bytes_per_second = cfg.lineBytesPerSecond;
    }
    // lib.optionalAttrs monitoring { metrics = "0.0.0.0:${toString metricsPort}"; }
  );

  image = pkgs.dockerTools.streamLayeredImage {
    name = "localhost/meeting";
    config = {
      Entrypoint = [ (lib.getExe meet) ];
      Cmd = [ "${settings}" ];
      User = "${toString uid}:${toString uid}";
    };
  };
in
{
  options.fleet.modules.meeting = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "The meeting server: joining two computers by a code, and the relay between two that cannot reach each other.";
    };
    homes = lib.mkOption {
      type = lib.types.listOf (lib.types.strMatching "[0-9a-f]{64}");
      default = [ ];
      example = [ "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a" ];
      description = "The homes it serves, by their ed25519 public keys in hex. Nobody else opens a room or uses the relay.";
    };
    roomsForAll = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Any other home may show a code here too, as a new one must: it is on nobody's list. The relay stays for `homes`, and half of the rooms do.";
    };
    exposeRemotely = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Reach it from outside, through the tunnel. Its name then leads there at home too.";
    };
    lineBytesPerSecond = lib.mkOption {
      type = lib.types.ints.positive;
      default = 2500000;
      description = "The most one computer may send through the relay, in bytes a second.";
    };
  };

  config = lib.mkIf cfg.enable {
    fleet = {
      webApps.meeting = {
        serviceName = "meeting";
        inherit port;
        healthPath = "/healthz";
        isolated = true;
        proxyProof = true;
        inherit (cfg) exposeRemotely;
        # One way in, so that the header above is always there.
        lanName = !cfg.exposeRemotely;
      };
      bridgeSubnets.iso-meeting = lib.mkDefault (
        config.fleet.allocations.subnet "iso-meeting" "10.89.243.0/24"
      );
      networkRuns.meeting.attachments = lib.optional monitoring "monitoring";
      logStacks.meeting = [ "meeting" ];

      # iroh's relay is the part with a release of its own to watch.
      manualPins.meeting = {
        version = "1.7.0";
        upstream = "n0-computer/iroh";
        containers = [ "meeting" ];
        pinnedIn = "agent/meet/Cargo.toml";
        note = "The relay inside it. It moves together with the computers' own iroh (agent/core/Cargo.toml).";
      };

      prometheusScrapes = lib.optional monitoring {
        job_name = "meeting";
        static_configs = [ { targets = [ "meeting:${toString metricsPort}" ]; } ];
      };
    };

    virtualisation.oci-containers.containers.meeting = mkRootlessContainer {
      image = "${image.imageName}:${image.imageTag}";
      imageStream = image;
      user = "${toString uid}:${toString uid}";
      extraOptions = [
        "--cap-drop=ALL"
        "--read-only"
        "--init"
        "--memory=512m"
        "--memory-swap=512m"
        "--pids-limit=128"
      ];
    };
  };
}
