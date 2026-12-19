# recyclarr — declaratively syncs TRaSH Guides custom formats + quality
# profiles into Radarr and Sonarr. No web UI.
#
# assets/recyclarr.yml is the single source of truth: one merged 2160p->
# 1080p profile per service ("Best Available" for Radarr, "WEB-2160p
# (Combined)" for Sonarr) — see that file's header for why merged rather
# than a 4K/HD pair. It is ADDITIVE: it creates the profiles + their custom
# formats and raises quality-definition max sizes to unlimited; it never
# reassigns existing movies/series to a profile (that stays a manual opt-in
# in Radarr/Sonarr/Seerr).
#
# The image runs recyclarr's server: a long-running process with its own
# scheduler (default `0 0 * * *`, in the container's TZ — local midnight,
# clear of the 04:00 router reboot), an HTTP API on :7982 and health +
# metrics on :7983. Nothing is published: prometheus scrapes :7983 over the
# monitoring bridge, feeding the Media › Recyclarr dashboard (sync outcomes,
# duration, *arr API calls, warning/error lines). It does NOT sync at start
# and skips syncs it missed while down; to apply a change now, queue one:
#
#   sudo -u <operator> env HOME=<home> XDG_RUNTIME_DIR=/run/user/<uid> \
#     podman exec recyclarr recyclarr sync
#
# The server refuses to start without RECYCLARR_API_KEY: minted on the box
# by recyclarr-api-key.service under fleet.machineState (rotate by deleting
# the file and restarting podman-recyclarr). It also refuses to start if ANY
# yml under /config/configs is invalid — that dir is live state, not this
# repo, so a stray template there takes the whole container down.
#
# downloads contributes the private *arr link and named peers. Their
# API keys are sops-encrypted in env.sops (RADARR_API_KEY + SONARR_API_KEY).

{
  config,
  appRun,
  lib,
  pkgs,
  mkRootlessContainer,
  mkDotenvSecret,
  ...
}:

let
  # A required HTTP dependency, at its address on the shared bridge.
  serviceUrl =
    name:
    let
      inherit (config.fleet.networkPlan.recyclarr.peers.${name}.address) host port protocol;
    in
    assert protocol == "tcp";
    "http://${host}:${toString port}";
  apiKeyEnv = "${config.fleet.machineState}/recyclarr/api-key.env";

  mintApiKey = pkgs.writeShellApplication {
    name = "recyclarr-api-key";
    runtimeInputs = [
      pkgs.openssl
      pkgs.coreutils
    ];
    text = ''
      ENV_FILE=${lib.escapeShellArg apiKeyEnv}
      OWNER=${lib.escapeShellArg config.fleet.operator.user}
      GROUP=${lib.escapeShellArg config.fleet.operator.group}
      ${builtins.readFile ./assets/api-key.sh}
    '';
  };
in
{
  options.fleet.modules.recyclarr.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Recyclarr — TRaSH Guides sync into Radarr and Sonarr.";
  };

  config = lib.mkIf config.fleet.modules.recyclarr.enable {
    fleet.daedalus.metricInputs."media.cleanup.loki" = "MEDIA_CLEANUP";
    # Monitoring scrapes the management port by name.
    fleet.networkRuns.recyclarr.attachments = [ "monitoring" ];

    fleet.prometheusScrapes = [
      {
        job_name = "recyclarr";
        static_configs = [ { targets = [ "recyclarr:7983" ]; } ];
      }
    ];

    fleet.grafanaDashboardsByFolder."Media".recyclarr =
      builtins.readFile ./assets/recyclarr-dashboard.json;

    sops.secrets."recyclarr-env" = mkDotenvSecret (
      config.fleet.site.moduleVault + "/recyclarr/env.sops"
    );

    # /config data dir (state, logs, resources). Container runs as its
    # image default UID 1000 -> host 100999 under rootless podman (no
    # privilege-drop in the entrypoint), so the dir must be 100999:100999.
    # Lives in the tv/ group: it exists to groom the *arrs' profiles.
    fleet.statePaths."${config.fleet.stateRoot}/tv/recyclarr".uid = 1000;

    systemd.services.recyclarr-api-key = {
      description = "Mint recyclarr's server API key";
      before = [ "podman-recyclarr.service" ];
      requiredBy = [ "podman-recyclarr.service" ];
      after = [ "local-fs.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = lib.getExe mintApiKey;
      };
    };

    virtualisation.oci-containers.containers.recyclarr = mkRootlessContainer {
      inherit ((appRun "recyclarr" "recyclarr")) image;

      volumes = [
        "${config.fleet.stateRoot}/tv/recyclarr:/config"
        "${
          pkgs.replaceVars ./assets/recyclarr.yml {
            sonarr = serviceUrl "sonarr";
            radarr = serviceUrl "radarr";
          }
        }:/config/recyclarr.yml:ro"
      ];

      environmentFiles = [
        config.sops.secrets."recyclarr-env".path
        apiKeyEnv
      ];
    };
  };
}
