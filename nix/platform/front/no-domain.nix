# A home without a domain (card 10.5). No name of it is known outside this
# computer, so the proxy can neither prove who it is nor sign anybody in for an
# app. Until it has a domain:
#
#   - the apps a new home offers first are opened through Daedalus
#     (./front.nix), under a name that each computer and phone of the home has;
#   - the home's own pages have such a name as well, and the controller is told
#     so (`DAEDALUS_NO_DOMAIN`, stacks/daedalus/controller.nix);
#   - this computer itself finds the name behind the proxy.
#
# With a domain, all of it is behind the proxy like the rest.
{
  config,
  lib,
  ...
}:
let
  inherit (config) fleet;
  starters = (lib.importJSON ../../../agent/src/controller/home/starters.json).apps;
  # Its place in the list, so its port stays when another app comes or goes.
  first = lib.imap0 (n: app: app // { port = 18100 + n; }) starters;
  # Not one a server has an app of its own for.
  on = lib.filter (app: !(app ? onServer) && fleet.modules.${app.id}.enable) first;
  each = value: lib.listToAttrs (map (app: lib.nameValuePair app.id (value app)) on);
in
{
  options.fleet.noDomain = lib.mkOption {
    type = lib.types.bool;
    readOnly = true;
    # What agent/init writes until the owner has a domain (RFC 8375).
    default = fleet.baseDomain == "home.arpa";
    description = "Whether this home has no domain yet.";
  };

  config = lib.mkIf fleet.noDomain {
    fleet.front.apps = each (app: lib.mkDefault app.port);
    # What the page says before the app is picked.
    virtualisation.oci-containers.containers = each (app: {
      extraOptions = [ "--memory=${toString app.memoryMb}m" ];
    });
    networking.hosts.${fleet.lanIp} = [ fleet.webApps.daedalus.hostname ];
  };
}
