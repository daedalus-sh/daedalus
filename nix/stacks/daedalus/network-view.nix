# Server › Network › Addresses, Inbound and Outbound, as facts (wave 6.6.5): the
# effective record a screen shows beside its winning source (spec 3, "Show
# defaults, overrides, effective values and restart list together").
#
# - `inbound`: every web app the site may set (`sitePolicy`), its hostname,
#   effective reach and sign-in, what it allows, and which file won.
# - `exits`: each VPN exit by ID, its vault reference (never its contents)
#   and the runs that leave through it; `runs`: each VPN tenant's exit, the
#   exits it may move to, the source of the choice and what a move restarts.
# - `proxies`: each direct client's approved forward proxies and the one
#   selected, if any.
#
# Names, IDs and choices only: no address, key or vault content.
{ config, lib, ... }:
let
  cfg = config.fleet;
  selections = cfg.httpSelections or { };
  overrides = cfg.allocations.overrides or { };
  exits = cfg.allocations.exits or { };
  placement = cfg.exitPlacement or { };
  inbound = lib.mapAttrs (
    name: w:
    let
      chosen = selections.${name} or null;
      own = w.sitePolicy.ownLogin;
    in
    {
      inherit (w) hostname;
      reach = if w.exposeRemotely then "public" else "home";
      signIn =
        if w.auth == "oidc" then
          "box"
        else if own then
          "own"
        else
          "none";
      reachSource = if chosen == null || chosen.reach == null then "module" else chosen.reachSource;
      signInSource = if chosen == null || chosen.signIn == null then "module" else "network";
      allows = {
        inherit (w.sitePolicy) ownLogin boxLogin allowPublic;
      };
    }
  ) (lib.filterAttrs (_: w: w.sitePolicy != null) cfg.webApps);
  runs = lib.mapAttrs (_: p: {
    inherit (p)
      app
      exit
      eligible
      source
      ;
    restartByExit = p.restartByExit or { };
  }) placement;
in
{
  config.fleet.export.domains.connectivity = {
    schemaVersion = 1;
    data = {
      inherit inbound runs;
      exits = lib.mapAttrs (id: e: {
        vault = e.vault or null;
        keyExpiry = e.keyExpiry or null;
        tenants = lib.sort lib.lessThan (lib.attrNames (lib.filterAttrs (_: p: p.exit == id) placement));
      }) exits;
      proxies = lib.mapAttrs (id: allowed: {
        inherit allowed;
        selected = overrides.proxies.${id} or null;
      }) (cfg.forwardProxyPeers or { });
    };
  };
}
