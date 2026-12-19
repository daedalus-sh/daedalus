# qBittorrent's WebUI authentication, converged through its own API.
#
# qBittorrent can skip its login for two kinds of caller: those on
# localhost, and those in a "subnet whitelist". The whitelist used to hold
# every private range, which let any LAN device, and traefik's /api bypass
# with it, read and drive qBittorrent without a password. What is declared
# now, and why each grant exists:
#
#   bypass_local_auth = true
#     The callers on 127.0.0.1 are the tenants of gluetun's netns. One of
#     them cannot log in: gluetun's VPN_PORT_FORWARDING_UP_COMMAND (stacks/
#     downloads) is a bare busybox wget that POSTs the forwarded port to
#     setPreferences. Shelfmark also relies on it (its header). Sonarr,
#     Radarr and Prowlarr dial localhost too and carry the password anyway.
#     Traefik and the private readers arrive on bridge addresses, never on
#     the loopback, so this grant reaches nothing outside the netns.
#
#   bypass_auth_subnet_whitelist = Cleanuparr's address on its private
#   gluetun-cleanuparr link, /32
#     Cleanuparr's qBittorrent client has no username or password set, and
#     its settings live only in its SQLite behind its UI (no env override),
#     so there is no declarative way to hand them over. Once the operator
#     enters `admin` and the WebUI password in Cleanuparr › Settings ›
#     Download Clients, drop this entry and the whitelist turns off.
#
# Everyone else logs in: the modules reader (QBT_USER/QBT_PASS,
# stacks/tv/calls.nix), and a browser after Pocket ID.
#
# The converge logs in with QBT_USER/QBT_PASS from the service keys, reads
# the three preferences, and sets them only when they differ. It runs after
# every qBittorrent start (PartOf) and daily, so a change made in the UI is
# put back.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  keys = config.sops.secrets."daedalus-service-keys".path or null;
  enabled = config.fleet.modules.tv.enable && config.fleet.modules.downloads.enable && keys != null;

  unit = "qbittorrent-auth";
  container = "podman-qbittorrent.service";

  whitelist = lib.optional config.fleet.modules.cleanuparr.enable "${config.fleet.allocations.peer "gluetun-cleanuparr" "reader"}/32";

  prefs = builtins.toJSON {
    bypass_local_auth = true;
    bypass_auth_subnet_whitelist_enabled = whitelist != [ ];
    bypass_auth_subnet_whitelist = lib.concatStringsSep "\n" whitelist;
  };

  converge = pkgs.writeShellApplication {
    name = unit;
    runtimeInputs = [
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.gnused
      pkgs.jq
      pkgs.podman
      pkgs.util-linux # runuser
    ];
    text = ''
      OPERATOR=${lib.escapeShellArg config.fleet.operator.user}
      RUNTIME_DIR=${lib.escapeShellArg config.fleet.operator.runtimeDir}
      CONTAINER=qbittorrent
      PORT=${toString (config.fleet.allocations.tcp "qbittorrent")}
      KEYS=${lib.escapeShellArg (toString keys)}
      PREFS=${lib.escapeShellArg prefs}
      ${builtins.readFile ./assets/qbittorrent-auth.sh}
    '';
  };

  serviceConfig = {
    Type = "oneshot";
    ExecStart = lib.getExe converge;
    PrivateTmp = true;
    # 3 = the login was refused. Retrying would earn the loopback a ban.
    RestartPreventExitStatus = 3;
  };
in
{
  config = lib.mkIf enabled {
    fleet.monitoredJobs = {
      ${unit} = { };
      "${unit}-daily" = { };
    };

    systemd.services.${unit} = {
      description = "Converge qBittorrent's WebUI authentication bypasses";
      after = [ container ];
      wants = [ container ];
      partOf = [ container ];
      wantedBy = [
        "multi-user.target"
        container
      ];
      serviceConfig = serviceConfig // {
        RemainAfterExit = true;
        Restart = "on-failure";
        RestartSec = "60s";
      };
      startLimitIntervalSec = 900;
      startLimitBurst = 5;
    };

    systemd.services."${unit}-daily" = {
      description = "Converge qBittorrent's WebUI authentication bypasses (daily)";
      after = [ container ];
      inherit serviceConfig;
    };
    systemd.timers."${unit}-daily" = {
      description = "Converge qBittorrent's WebUI authentication daily";
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnCalendar = "*-*-* 05:23:00";
        Persistent = true;
      };
    };
  };
}
