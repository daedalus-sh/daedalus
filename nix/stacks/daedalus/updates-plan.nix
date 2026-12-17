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
{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    verbsDir
    mkAgent
    ;

  traceDir = "${verbsDir}/updates-trace";

  compareScript = mkAgent {
    name = "daedalus-updates-compare";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    vars = {
      VERBS_DIR = verbsDir;
      TRACE_DIR = traceDir;
      RESULTS = "${verbsDir}/updates-compare.jsonl";
    };
    files = [ ./host/updates-compare.sh ];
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

  config =
    lib.mkIf (config.fleet.modules.daedalus.enable && config.fleet.daedalus.updatesPlan == "compare")
      {
        systemd.services."daedalus-image-update@" = traced;
        systemd.services."daedalus-version-update@" = traced;
        systemd.services."daedalus-engine-update@" = traced;
        # A trace holds the request, the pins and the error tails a status
        # already shows: root's, and gone after a month.
        systemd.tmpfiles.rules = [ "d ${traceDir} 0700 root root 30d" ];
      };
}
