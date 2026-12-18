# daedalus-site — where the control plane keeps the site's pending edits
# (Daedalus 1.0 area 6.5), and who plans and starts an Apply. Part of the
# daedalus stack (daedalus.nix holds the switch); never imports its siblings.
# The controller's half is a flag in its config (controller.nix reads
# `fleet.daedalus.siteDraft` and `fleet.daedalus.applyOwner`); the app's half
# reads /export/draft.json and /export/apply.json (app
# host/contract/domains/draft.ts, apply.ts).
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
  options.fleet.daedalus = {
    siteDraft = lib.mkOption {
      type = lib.types.enum [
        "off"
        "settings"
        "store"
      ];
      default = "off";
      description = ''
        Where the site draft (the edits an Apply has not taken yet) lives.
        `off`: the app's `site.draft` setting in its database, and the
        controller offers no `site.draft.*`.
        `settings`: the setting too, with `site.draft.*` still offered so
        the app can read a draft the store holds back into it.
        `store` (Daedalus 1.0 wave 6.5.3): the controller's store, behind
        `site.draft.*`. The app moves the draft at its first read after the
        switch, either way: into the store when this says `store`, and the
        latest revision back into the setting when it says `settings` again.
        Only one place holds the draft at a time. Leave the store through
        `settings`, never straight to `off`, and go to `off` only once the
        app has read the draft back (the setting no longer names the store).
      '';
    };

    applyOwner = lib.mkOption {
      type = lib.types.enum [
        "node"
        "rust"
      ];
      default = "node";
      description = ''
        Who plans, approves and starts an Apply.
        `node`: the app (host/apply-flow.ts), as before Daedalus 1.0.
        `rust` (wave 6.5.4): the controller's `apply.*`. The app's doors (the
        Apply bar, the button, the phone's `/api/v1/apply`, the MCP
        `apply.preview`, `apply` and `site.get`) ask it and keep their own
        answers' shapes; the app still owns the registry and hands its rows
        and apps.json to the controller through one read. Needs the draft in
        the store (`siteDraft = "store"`) and the controller's private web
        door (`privateWeb`), which is how it reaches the app. Back to `node`
        is a rebuild; an Apply the controller started is then reconciled by
        nobody, so switch back only with none running.
      '';
    };

    modulesWriter = lib.mkOption {
      type = lib.types.enum [
        "legacy"
        "core"
      ];
      default = "legacy";
      description = ''
        Where an Apply writes the module keys: each module's switch, a game
        server's roster, a coding-agent server's hidden projects, the label of
        the hostname a module publishes under its own id, and a web app's
        reach. `legacy`: `site.json`'s `modules` member, which wins over
        `modules.json` (platform/site.nix). `core` (Daedalus 1.0 wave 6.5.5):
        the controller's Apply writes them to `modules.json` (the module's
        `enabled` and its settings `players`, `hiddenProjects` and `label`)
        and `network.json` (`overrides.http.<app>.reach`), and the first
        Apply after the switch moves the ones `site.json` still holds there
        and deletes the member: the built system is the same before and
        after (check-site-modules-built.sh). Needs the controller to run
        Apply (`applyOwner = "rust"`). Back to `legacy` keeps the keys where
        they are: `modules.json` holds them, and the next edit from a page
        goes to `site.json` again, over them.
      '';
    };
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable (
    lib.mkMerge [
      {
        fleet.export.domains.draft.data.owner =
          if config.fleet.daedalus.siteDraft == "store" then "store" else "settings";
        fleet.export.domains.apply.data.owner = config.fleet.daedalus.applyOwner;
        assertions = [
          {
            assertion =
              config.fleet.daedalus.applyOwner == "node" || config.fleet.daedalus.siteDraft == "store";
            message = ''fleet.daedalus.applyOwner = "rust" needs fleet.daedalus.siteDraft = "store": the controller plans from the draft it holds.'';
          }
          {
            assertion = config.fleet.daedalus.applyOwner == "node" || config.fleet.daedalus.privateWeb;
            message = ''fleet.daedalus.applyOwner = "rust" needs fleet.daedalus.privateWeb: the controller reads the app's inputs through its socket.'';
          }
          {
            assertion =
              config.fleet.daedalus.modulesWriter == "legacy" || config.fleet.daedalus.applyOwner == "rust";
            message = ''fleet.daedalus.modulesWriter = "core" needs fleet.daedalus.applyOwner = "rust": the app's Apply writes the module keys into site.json.'';
          }
        ];
      }

      # What the controller's Apply needs to move the module keys (wave
      # 6.5.5): the web apps whose reach network.json may set, and that the
      # writer is on (the app renders site.json without the member then).
      # Each module's switch as built is the modules export.
      (lib.mkIf (config.fleet.daedalus.modulesWriter == "core") {
        fleet.export.domains.apply.data.modules = {
          writer = "core";
          http = builtins.attrNames (lib.filterAttrs (_: w: w.sitePolicy != null) config.fleet.webApps);
        };
      })

      # Asked only by the controller's `apply.run`, before it plans an Apply
      # after one nobody saw end. A refusal is the controller's to report, so
      # it does not mail.
      (lib.mkIf (config.fleet.daedalus.applyOwner == "rust") (mkRootVerb {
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
      }))
    ]
  );
}
