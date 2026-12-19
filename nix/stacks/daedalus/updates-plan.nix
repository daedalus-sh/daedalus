# updates-plan — the Rust updaters planning beside the bash verbs (Daedalus
# 1.0 wave 6.7.2). Part of the daedalus stack (daedalus.nix holds the
# switch); never imports its siblings.
#
# With `fleet.daedalus.updatesPlan = "compare"` the image, version and engine
# update units (the last also runs the Claude Code pin) get UPDATES_TRACE,
# and each verb writes the steps it takes there (host/update-trace.sh). Once
# the run has ended, host/updates-compare.sh replays the trace against the
# machine in agent/updates and keeps the verdict in
# `<verbs>/updates-compare.jsonl`. The verbs still act; nothing here changes
# what a run does, and `off` writes nothing at all.
#
# With `fleet.daedalus.updatesQueue` (wave 6.7.3) the update queue, its runs
# and the computed lists move to the controller's store (agent store crate
# `ownership::updates`); the app hands the queue over on its next read
# (app/src/core/update-queue.ts) and takes it back when asked for `settings`.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    verbsDir
    controllerDir
    mkAgent
    ;

  traceDir = "${verbsDir}/updates-trace";
  # The comparisons, counted by kind and verdict (host/updates-compare.sh),
  # exported by the controller's metrics page (controller/updates_plan.rs).
  countsFile = "${verbsDir}/updates-compare-counts.json";

  compareScript = mkAgent {
    name = "daedalus-updates-compare";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
      pkgs.util-linux
    ];
    vars = {
      VERBS_DIR = verbsDir;
      TRACE_DIR = traceDir;
      RESULTS = "${verbsDir}/updates-compare.jsonl";
      COUNTS = countsFile;
    };
    files = [ ./host/updates-compare.sh ];
    # SC2016: the counter is a jq program ($k, $v are jq's variables).
    excludeShellChecks = [ "SC2016" ];
  };

  # Each unit a traced verb runs in. The compare runs after the unit's own
  # ExecStopPost (its reaper), so the status it reads is final.
  traced = {
    serviceConfig = {
      Environment = [ "UPDATES_TRACE=${traceDir}/%i.jsonl" ];
      ExecStopPost = lib.mkAfter [ "${lib.getExe compareScript} %i" ];
    };
  };
in
{
  options.fleet.daedalus.updatesPlan = lib.mkOption {
    type = lib.types.enum [
      "off"
      "compare"
    ];
    default = "off";
    description = ''
      Whether the Rust updaters (agent/updates) plan beside the bash update
      verbs. `off`: the verbs run as before and write no trace. `compare`
      (Daedalus 1.0 wave 6.7.2): each image, version, engine and Claude Code
      run also writes its steps to `<verbs>/updates-trace/<run>.jsonl`, and
      when it ends the trace is replayed against the plan the same request
      makes; the verdict (match, differ, cut, invalid) is appended to
      `<verbs>/updates-compare.jsonl` and to the unit's journal. The bash
      verbs still act either way.
    '';
  };

  options.fleet.daedalus.claudeCheckOnly = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = ''
      Temporarily restrict the Rust Claude Code pin unit to comparing the
      current pin with the published release. A differing release refuses
      the run before fetching a manifest, changing Git or rebuilding.
    '';
  };

  options.fleet.daedalus.engineUpdater = lib.mkOption {
    type = lib.types.enum [
      "bash"
      "rust"
    ];
    default = "bash";
    description = "Select the engine update driver only between runs. The root watcher waits for store readiness and checks the activated generation.";
  };

  options.fleet.daedalus.maintenanceUpdater = lib.mkOption {
    type = lib.types.enum [
      "bash"
      "rust"
    ];
    default = "bash";
    description = ''
      Executor for version updates, the Claude Code pin and planned
      restarts. The Rust drivers keep the existing root units, status
      files and rebuild locks. Change only between runs, after checking
      for unfinished work in the root unit's maintenance journals.
    '';
  };

  options.fleet.daedalus.imageUpdater = lib.mkOption {
    type = lib.types.enum [
      "bash"
      "rust"
    ];
    default = "bash";
    description = ''
      What runs an image update (Daedalus 1.0 wave 6.7.4). `bash`: the verb
      host/image-update.sh, as before. `rust`: the image machine in
      agent/updates, driven by `daedalus-agent image-update` in the same root
      unit, which holds the rebuild lock and writes the same status file; each
      effect it asks for (resolve, pull, the lock file, commit, build, switch,
      verify, revert, push) is one call of host/image-run.sh, made of the bash
      verb's own helpers. Switch with no image update running; going back to
      `bash` needs nothing else, since both leave the same status and commits.
    '';
  };

  options.fleet.daedalus.updatesQueue = lib.mkOption {
    type = lib.types.enum [
      "off"
      "settings"
      "store"
    ];
    default = "off";
    description = ''
      Where the update queue, its runs and the computed update lists live
      (Daedalus 1.0 wave 6.7.3). `off`: the app's `updates.queue` setting,
      as before, and the controller offers no `updates.*`. `store`: the
      controller's store holds the queue and admits every update verb's run
      (one scheduler for every door); the app moves its queue there on its
      next read. `settings`: the app's setting again, with the controller's
      `updates.*` still offered so the app can take the queue back; go from
      `store` to `settings`, never straight to `off`, and to `off` only once
      the app has read the queue back. Switch with no update running.
    '';
  };

  config = lib.mkMerge [
    (lib.mkIf
      (config.fleet.modules.daedalus.enable && config.fleet.daedalus.maintenanceUpdater == "rust")
      {
        systemd.tmpfiles.rules = [ "d ${verbsDir}/maintenance 0700 root root 30d" ];
      }
    )
    (lib.mkIf (config.fleet.modules.daedalus.enable && config.fleet.daedalus.engineUpdater == "rust") {
      assertions = [
        {
          assertion =
            config.fleet.daedalus.maintenanceUpdater == "rust"
            && config.fleet.daedalus.updatesQueue == "store"
            && config.fleet.daedalus.privateWeb;
          message = "The Rust engine updater requires the Rust maintenance drivers, private controller and update store.";
        }
      ];
      systemd.services.daedalus-controller.environment.DAEDALUS_ENGINE_READY =
        "${controllerDir}/engine-ready";
    })
    (lib.mkIf config.fleet.daedalus.claudeCheckOnly {
      assertions = [
        {
          assertion = config.fleet.daedalus.maintenanceUpdater == "rust";
          message = "claudeCheckOnly needs maintenanceUpdater = rust to enforce verification-only runs.";
        }
      ];
    })
    (lib.mkIf config.fleet.modules.daedalus.enable {
      systemd.services.daedalus-controller.environment.DAEDALUS_UPDATES_REQUIRE_STORE = lib.mkIf (
        config.fleet.daedalus.updatesQueue == "store"
      ) "1";
      fleet.export.domains.updates.data.queue =
        if config.fleet.daedalus.updatesQueue == "store" then "store" else "settings";
    })
    (lib.mkIf (config.fleet.modules.daedalus.enable && config.fleet.daedalus.updatesPlan == "compare") {
      systemd.services."daedalus-image-update@" = traced;
      systemd.services."daedalus-version-update@" = traced;
      systemd.services."daedalus-engine-update@" = traced;
      # The counts, for the controller's metrics page.
      systemd.services.daedalus-controller.environment.DAEDALUS_UPDATES_PLAN_COUNTS = countsFile;
      # A trace holds the request, the pins and the error tails a status
      # already shows: root's, and gone after a month.
      systemd.tmpfiles.rules = [ "d ${traceDir} 0700 root root 30d" ];
    })
  ];
}
