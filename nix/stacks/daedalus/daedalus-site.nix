# daedalus-site — the site's pending edits and the Apply (Daedalus 1.0 area
# 6.5). Part of the daedalus stack (daedalus.nix holds the switch); never
# imports its siblings. Since wave 6.5.6 the controller alone holds the draft
# (`site.draft.*`), plans, approves and starts every Apply (`apply.*`, over
# host/apply-run.sh) and writes the module keys to modules.json and
# network.json, never site.json; controller.nix turns all three on. The app
# reads /export/apply.json (app host/contract/domains/apply.ts) and serves
# none of it: the browser reaches it through the controller's private web
# door, so that door is required.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    prevDir
    siteLock
    mkAgent
    mkRootVerb
    operatorHomeVars
    commitVars
    ;

  # What became of an Apply the controller started and nobody saw end:
  # host/apply-reconcile.sh. Root for the rebuild lock; every git call drops
  # to the operator. Reads only.
  reconcileScript = mkAgent {
    name = "daedalus-apply-reconcile";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.git
      pkgs.jq
      pkgs.util-linux # setpriv, flock
    ];
    vars =
      operatorHomeVars
      // commitVars
      // {
        PREV_DIR = prevDir;
        SITE_LOCK = siteLock;
        SITE_DIR = config.fleet.site.path;
        LOCKFILE = config.fleet.rebuildLock;
      };
    files = [
      ./host/lib.sh
      ./host/site-lib.sh
      ./host/apply-reconcile.sh
    ];
  };
in
{
  config = lib.mkIf config.fleet.modules.daedalus.enable (
    lib.mkMerge [
      {
        # Who plans and starts an Apply, and where it writes the module keys:
        # the controller, into their own files. What the Apply needs to move
        # them (wave 6.5.5): the web apps whose reach network.json may set.
        # Each module's switch as built is the modules export.
        fleet.export.domains.apply.data = {
          owner = "rust";
          modules = {
            writer = "core";
            http = builtins.attrNames (lib.filterAttrs (_: w: w.sitePolicy != null) config.fleet.webApps);
          };
        };
        assertions = [
          {
            assertion = config.fleet.daedalus.privateWeb;
            message = "fleet.daedalus.privateWeb is required: since Daedalus 1.0 wave 6.5.6 the controller alone serves the site, the settings and the Apply, through its private web door.";
          }
        ];
      }

      # Asked only by the controller's `apply.run`, before it plans an Apply
      # after one nobody saw end. A refusal is the controller's to report, so
      # it does not mail.
      (mkRootVerb {
        verb = "apply-reconcile";
        unit = "daedalus-apply-reconcile";
        description = "Say what became of an Apply the controller started";
        verbDescription = "Find an Apply's commit by its operation; no write";
        script = reconcileScript;
        # The rebuild lock's minute and a git log.
        timeoutStartSec = 5 * 60;
        # The operation and its base: a few hundred bytes.
        payloadMax = 4096;
        monitored = false;
      })
    ]
  );
}
