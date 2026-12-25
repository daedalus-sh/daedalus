# The way from the proxy to the agent's own front, one app at a time. An app
# named here has no address at the proxy any more: no route, no name in the
# DNS, no tunnel, no sign-in client. It answers on this computer alone, at the
# port given, and the controller carries the visits of the home's own computers
# and phones to it (agent/src/controller/visits.rs). Take it out again and it is
# behind the proxy as before; its data is not touched either way.
#
# lib/plan/nixos.nix builds the app; this file says which may move, and keeps
# every other user of this computer off the port (guard.sh).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (config) fleet;
  cfg = fleet.front.apps;
  ids = lib.attrNames cfg;
  apps = fleet.plans.${config.networking.hostName}.apps;
  ports = map toString (lib.attrValues cfg);
  guard = lib.getExe (
    pkgs.writeShellApplication {
      name = "daedalus-front-guard";
      runtimeInputs = [
        config.networking.firewall.package
        pkgs.gnugrep
      ];
      text = builtins.readFile ./guard.sh;
    }
  );
in
{
  options.fleet.front.apps = lib.mkOption {
    type = lib.types.attrsOf lib.types.port;
    default = { };
    example = {
      photos = 18100;
    };
    description = ''
      The apps that are opened through Daedalus instead of the proxy, each
      with a free port of this computer. Whoever sits at a computer or phone
      of the home may then open it: the groups its sign-in asked for no longer
      count. Its address ends in `.localhost`, and its old one is gone.
    '';
  };

  config = lib.mkIf (cfg != { }) {
    assertions =
      map (
        id:
        let
          app = apps.${id} or { };
        in
        {
          assertion = app ? route;
          message = "fleet.front.apps: ${id} is not an app of this computer that people open.";
        }
      ) ids
      ++ map (id: {
        assertion = (apps.${id}.route.who or "devices") == "devices";
        message = "fleet.front.apps: ${id} is open to more than the home's own computers, and only the proxy can do that. Close it first.";
      }) ids
      ++ map (id: {
        assertion = (apps.${id}.signIn.as or null) == null;
        message = "fleet.front.apps: ${id} is told by the proxy who came, and Daedalus does not say that. It stays behind the proxy.";
      }) ids
      ++ [
        {
          assertion = lib.allUnique ports;
          message = "fleet.front.apps: two apps have the same port.";
        }
      ];

    # Up before any app it guards, and an app does not start without it.
    systemd.services.daedalus-front-guard = {
      description = "Keep other users of this computer off the apps opened through Daedalus";
      wantedBy = [ "multi-user.target" ];
      after = [ "firewall.service" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${guard} on ${toString fleet.operator.uid} ${lib.concatStringsSep " " ports}";
        ExecStop = "${guard} off";
      };
    };
  };
}
