# platform/hc-ping — report scheduled-job start/success/fail to the local
# healthchecks instance (modules/healthchecks). Complements OnFailure email:
# email fires when a job RUNS and fails; healthchecks also catches a job that
# stops running entirely — its check goes red when no ping arrives within the
# expected window.
#
# Units self-register via `fleet.monitoredJobs.<unit>.slug`
# (registry declared in platform/mail) from the module that owns
# them. Pings are best-effort (a result ping that cannot be delivered is
# retried for ten minutes, so a job that ran during boot does not go red): the
# curl runs with the systemd "-+" prefix (root + no sandbox, matching the
# unit's existing zfs-allow hooks) so it can read the 0400 ping-key secret
# and reach the network even from the sandboxed syncoid user, and it always
# exits 0 so a healthchecks outage never fails the underlying job. Checks
# self-provision on first ping (?create=1); set each check's period + grace
# in the healthchecks UI.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  baseUrl = "https://hc.${config.fleet.baseDomain}/ping";
  keyPath = config.sops.secrets."hc-ping-key".path;

  # hc-ping <slug> [start|fail]. A result ping that cannot be delivered is
  # retried for ten minutes by a transient unit (hc-ping.sh).
  hcPing = lib.getExe (
    pkgs.writeShellApplication {
      name = "hc-ping";
      runtimeInputs = [
        pkgs.coreutils
        pkgs.curl
        pkgs.systemd
      ];
      text = ''
        BASE_URL=${lib.escapeShellArg baseUrl}
        KEY_PATH=${lib.escapeShellArg keyPath}
        ${builtins.readFile ./hc-ping.sh}
      '';
    }
  );

  # ExecStopPost: map systemd $SERVICE_RESULT to a success/fail ping.
  hcPingResult = lib.getExe (
    pkgs.writeShellApplication {
      name = "hc-ping-result";
      text = ''
        HC_PING=${lib.escapeShellArg hcPing}
        ${builtins.readFile ./hc-ping-result.sh}
      '';
    }
  );
in
{
  options.fleet.hcPing.keySopsFile = lib.mkOption {
    type = lib.types.nullOr lib.types.path;
    default = null;
    example = lib.literalExpression "./sops/ping-key.sops";
    description = ''
      The sops-encrypted (binary format) ping key of the healthchecks project
      the dead-man pings report to. The host's file, handed in. Null: no unit
      is given ping hooks — `fleet.monitoredJobs` slugs are simply unused.
    '';
  };

  config = lib.mkIf (config.fleet.hcPing.keySopsFile != null) {
    sops.secrets."hc-ping-key" = {
      sopsFile = config.fleet.hcPing.keySopsFile;
      format = "binary";
      key = "";
      # Root-only: the "-+" prefixed pings run as root. Low-sensitivity token.
      mode = "0400";
    };

    # Append start/result pings to each registered unit with a slug.
    # mkAfter keeps them after the units' own Exec hooks (e.g. syncoid's
    # zfs-allow / zfs-unallow). Set each check's period + grace in the
    # healthchecks UI (checks self-provision on first ping).
    systemd.services = lib.mapAttrs (_unit: job: {
      serviceConfig = {
        ExecStartPre = lib.mkAfter [ "-+${hcPing} ${job.slug} start" ];
        ExecStopPost = lib.mkAfter [ "-+${hcPingResult} ${job.slug}" ];
      };
    }) (lib.filterAttrs (_: j: j.slug != null) config.fleet.monitoredJobs);
  };
}
