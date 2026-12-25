# The home in rows, for the control plane (/export/homes.json): its computers,
# its domains, every name with what opens there, by which door and for whom,
# and where each thing lives with the number of that home. The resolver takes
# the same rows for the apps it plans (runner/runner.nix); here is everything
# this machine publishes, also what a module with its own code makes.
{ config, lib, ... }:
let
  inherit (config) fleet;
  rows = import ../lib/plan/rows.nix { inherit lib; } config;
  enabled = lib.filter (id: fleet.modules.${id}.enable or false) (
    lib.attrNames fleet.moduleDefinitions
  );
  # web app -> the module whose page it is, where the names differ.
  pages = lib.mergeAttrsList (
    map (id: lib.mapAttrs (_: _: id) (fleet.moduleDefinitions.${id}.native.routes or { })) enabled
  );
  signIn = map (a: a.name) rows.signIn;
  # The window of a model server on another computer: that computer's.
  windows = lib.listToAttrs (
    map (n: lib.nameValuePair "lemonade-${n.name}" "lemonade/${n.name}") (
      fleet.nodesOffering "lemonade"
    )
  );
  addresses = rows.addresses (
    lib.concatLists (
      lib.mapAttrsToList (
        id: w:
        map (
          name:
          rows.toAddress {
            inherit name;
            app = if lib.elem name signIn then "sign-in" else windows.${id} or pages.${id} or id;
            who =
              if !w.exposeRemotely then
                "devices"
              else if w.auth == "oidc" then
                "invited"
              else
                "everyone";
            homeNetwork = w.lanName;
          }
        ) ([ w.hostname ] ++ w.aliases)
      ) fleet.webApps
    )
  );
in
{
  fleet.export.domains.homes.data = {
    computers = {
      ${rows.machine} = {
        system = "nixos";
        timezone = config.time.timeZone;
        # The one folder its apps are in, unless one is recorded elsewhere.
        folder = fleet.stateRoot;
      };
    }
    // lib.listToAttrs (map (n: lib.nameValuePair n.name { system = n.os; }) fleet.nodes);
    inherit (rows) domains;
    inherit addresses;
    homes =
      lib.genAttrs (enabled ++ lib.attrNames fleet.apps ++ map (a: a.app) (lib.attrValues addresses)) (
        _: rows.at rows.machine
      )
      // lib.listToAttrs (
        map (n: lib.nameValuePair "lemonade/${n.name}" (rows.at n.name)) (fleet.nodesOffering "lemonade")
      )
      // rows.jobs;
  };
}
