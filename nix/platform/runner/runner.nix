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
  resolver = pkgs.callPackage ../../pkgs/daedalus-plan.nix { };
  # What the resolver reads (agent/plan/src/resolve.rs, `Input`). Nothing here
  # may come from what a plan becomes, `fleet.webApps` first of all.
  input = {
    inherit machine;
    site = {
      name = machine;
      timezone = config.time.timeZone;
      inherit (fleet)
        baseDomain
        images
        ;
      inherit (fleet.site) labels;
      issuer = fleet.sso.issuerUrl;
      databaseHost = fleet.offers.database.run or null;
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
    ) (lib.attrNames fleet.planned)) (_: null)) fleet.moduleDefinitions;
    apps = lib.mapAttrs (id: chosen: { owners = ownersOf id; } // chosen) fleet.planned;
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

  config.assertions = lib.mapAttrsToList (
    id: app:
    let
      planned = "${fleet.site.labels.${id} or app.route.host or id}.${fleet.baseDomain}";
      inherit (fleet.webApps.${id}) hostname;
    in
    {
      assertion = hostname == planned;
      message = "${id} answers at ${hostname}, and the plan says ${planned}. Choose its name in the site (`label`), not in Nix.";
    }
  ) (lib.filterAttrs (_: app: app ? route) fleet.plans.${machine}.apps);
}
