# The plans (what each machine runs, one document per machine) and this
# machine's runner, which carries its own out. Every converted module adds what
# the site chose for its app to `planned`; the resolver (agent/plan) turns that
# and the manifests into the plan while Nix evaluates, so a plan is never older
# than what it was made from. NixOS then builds each app from what `plans`
# gives back, never from the module.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  check = import ../../lib/plan/check.nix { inherit lib; };
  # This machine is the only one that runs apps, and its runner is NixOS.
  machine = config.networking.hostName;
  runner = import ../../lib/plan/nixos.nix { inherit lib; };
  rows = import ../../lib/plan/rows.nix { inherit lib; } config;
  inherit (config) fleet;
  # app -> folder -> whose it is, where the site said so.
  ownersOf =
    id:
    lib.mapAttrs (_: p: p.owner) (lib.filterAttrs (_: p: p.owner != null) (fleet.places.${id} or { }));
  # app -> the modules that do what it needs.
  doing =
    m:
    lib.concatMap (
      n: lib.optional (n ? role && fleet.offers ? ${n.role}) fleet.offers.${n.role}.module
    ) (lib.attrValues m.needs);
  planned = lib.attrNames fleet.planned;
  webOf = id: fleet.moduleDefinitions.${id}.services.web or null;
  # The name the site chose, else the app's own.
  addressOf =
    id:
    let
      web = webOf id;
    in
    lib.optional (web != null) {
      name = "${fleet.site.labels.${id} or web.host or id}.${fleet.baseDomain}";
      app = id;
    };
  # Who can open it, where the site said so (`fleet.site.public`, then
  # network.json). Else the app's own setting says, in the resolver.
  whoOf =
    id:
    let
      reach = (fleet.allocations.overrides.http or { }).${id}.reach or null;
      public = fleet.site.public.${id} or (if reach == null then null else reach == "public");
    in
    lib.optionalAttrs (public != null) {
      who =
        if !public then
          "devices"
        else if (webOf id).signIn or null == "box" then
          "invited"
        else
          "everyone";
    };
  resolver = pkgs.callPackage ../../pkgs/daedalus-plan.nix { };
  # What the resolver reads (agent/plan/src/resolve.rs, `Input`). Nothing here
  # may come from what a plan becomes, `fleet.webApps` first of all.
  input = {
    inherit machine;
    home = {
      computers.${machine} = {
        timezone = config.time.timeZone;
        inherit (fleet) images;
      };
      inherit (rows) domains;
      addresses = rows.addresses (
        map rows.toAddress (rows.signIn ++ lib.optionals rows.hasDoor (lib.concatMap addressOf planned))
      );
      homes = rows.jobs // lib.genAttrs planned (_: rows.at machine);
      mail =
        if fleet.mail.enable then
          {
            host = fleet.mail.smtpHost;
            port = fleet.mail.smtpPort;
            inherit (fleet.mail) sender;
          }
        else
          null;
    };
    roles = lib.mapAttrs (_: o: o.module) fleet.offers;
    # Each app's, and those it needs or takes a folder of.
    modules = builtins.intersectAttrs (lib.genAttrs (lib.concatMap (
      id:
      let
        m = fleet.moduleDefinitions.${id};
      in
      [ id ]
      ++ doing m
      ++ lib.concatMap (r: lib.optional (r ? owner) r.owner) (lib.attrValues m.resources)
      ++ lib.attrValues (ownersOf id)
    ) planned) (_: null)) fleet.moduleDefinitions;
    apps = lib.mapAttrs (
      id: chosen:
      {
        owners = ownersOf id;
        # The proxy answers the whole home network.
        homeNetwork = true;
      }
      // whoOf id
      // chosen
    ) fleet.planned;
  };
  answer = lib.importJSON (
    pkgs.runCommand "plan-${machine}.json" {
      input = builtins.toJSON input;
      passAsFile = [ "input" ];
      preferLocalBuild = true;
      allowSubstitutes = false;
    } "${lib.getExe resolver} <$inputPath >$out"
  );
  plan =
    answer.plan or (throw "There is no plan for ${machine}:\n${
      lib.concatMapStrings (why: "- ${why}\n") answer.refused
    }");
in
{
  options.fleet = {
    planned = lib.mkOption {
      type = lib.types.attrsOf lib.types.raw;
      internal = true;
      default = { };
      description = "What the site chose for each app: its settings, and which entered secrets it has.";
    };
    plans = lib.mkOption {
      type = lib.types.attrsOf lib.types.raw;
      internal = true;
      readOnly = true;
      description = "One document per machine, already accepted by its runner. Names of secrets, never values.";
      default.${machine} = check runner plan;
    };
    runner.package = lib.mkOption {
      type = lib.types.package;
      internal = true;
      readOnly = true;
      description = "`fleet-runner`: check, apply, observe and undo this machine's plan (nixos.sh). Nothing else runs `nixos-rebuild`.";
      default = pkgs.writeShellApplication {
        name = "fleet-runner";
        runtimeInputs = [
          config.system.build.nixos-rebuild # the system's own: ng, named nixos-rebuild
          config.nix.package
          config.systemd.package
          pkgs.gawk
          pkgs.jq
        ];
        text = builtins.readFile ./nixos.sh;
      };
    };
  };

  config.assertions =
    lib.mapAttrsToList
      (
        id: app:
        let
          inherit (app) route;
          web = fleet.webApps.${id};
          public = route.who or "devices" != "devices";
        in
        {
          assertion = !(route ? door) || web.hostname == route.name && web.exposeRemotely == public;
          message =
            if web.hostname != route.name then
              "${id} answers at ${web.hostname}, and the plan says ${route.name}. Choose its name in the site (`label`), not in Nix."
            else
              "${id} is ${
                lib.optionalString (!web.exposeRemotely) "not "
              }open to the internet, and the plan says otherwise. Choose who can open it in the site, not in Nix.";
        }
      )
      (lib.filterAttrs (id: app: app ? route && !(fleet.front.apps ? ${id})) fleet.plans.${machine}.apps);
}
