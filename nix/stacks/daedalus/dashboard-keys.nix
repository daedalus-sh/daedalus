# The two tokens the control plane's container reads with itself, rendered
# into the env file it reads (`DASH_<n>`): the box's Cloudflare token and,
# once set from Settings › Integrations, the Vercel token. Every other
# service key stays in the host's one service-keys file
# (site/vault/modules/daedalus/service-keys.sops), read by the controller's
# readers alone (modules-reader.nix, controller.nix, the indexer key below):
# 6.1.6 withdrew them from the container. Part of the daedalus stack
# (daedalus.nix holds the switch); never imports its siblings.
#
# A stack that keeps a key the app still reads in its own secret renders that
# copy itself (fleet.dashboard.<id>.envFiles: pocket-id's, litellm's), so nothing in the
# secret tree exists twice. A missing token renders empty and its panel shows
# no data, rather than the page failing. The render dir is not
# /run/app-daedalus: that is the container unit's RuntimeDirectory, wiped
# whenever the container stops.
{
  config,
  lib,
  mkDotenvSecret,
  mkSecretRender,
  hostUid,
  ...
}:

let
  storePath = config.fleet.site.moduleVault + "/daedalus/service-keys.sops";
  storeFile = if builtins.pathExists storePath then storePath else null;
  indexerUid = hostUid config.fleet.daedalus.adapterUids.indexer;

  # The Vercel token the off-box list reads with: set from Settings ›
  # Integrations, which seals it into site/vault/. Until that first Apply
  # there is no file, nothing is declared, and the Apps page says Vercel is
  # not connected.
  vercelVault = "${config.fleet.site.runtimeSource}/vault/vercel-api-token.sops";
  haveVercel = builtins.pathExists vercelVault;

in
{

  config = lib.mkIf config.fleet.modules.daedalus.enable {
    sops.secrets."daedalus-service-keys" = lib.mkIf (storeFile != null) (
      lib.mkMerge [
        (mkDotenvSecret storeFile)
        (lib.mkIf config.fleet.daedalus.indexerComparison {
          restartUnits = [
            "daedalus-indexer-key.service"
            "podman-daedalus-indexer.service"
          ];
        })
      ]
    );

    # This reader can reach exactly one API. No shared env file enters it.
    systemd.services.daedalus-indexer-key =
      lib.mkIf config.fleet.daedalus.indexerComparison
        (mkSecretRender {
          description = "Render the single Prowlarr comparison credential";
          gates = [ "podman-daedalus-indexer.service" ];
          dir = "/run/daedalus-indexer-binding";
          file = "/run/daedalus-indexer-binding/key";
          prep = ''
            key=$(grep '^PROWLARR_API_KEY=' ${config.sops.secrets.daedalus-service-keys.path})
            key=''${key#PROWLARR_API_KEY=}
            [[ "$key" =~ ^[a-fA-F0-9]{32}$ ]] || exit 1
          '';
          content = "$key";
          # Read by the comparison reader alone, under its own uid
          # (controller.nix, `adapterUids`), never by the operator's.
          owner = indexerUid;
          group = indexerUid;
        });
    systemd.services.podman-daedalus-indexer = lib.mkIf config.fleet.daedalus.indexerComparison {
      requires = [ "daedalus-indexer-key.service" ];
      after = [ "daedalus-indexer-key.service" ];
    };

    # A rotation of the Cloudflare token (site/vault, rendered by
    # platform/site.nix): re-render the keys, then restart the app that reads
    # them at start.
    sops.templates."cloudflare-api-token.env".restartUnits = [
      "daedalus-dashboard-keys.service"
      "podman-app-daedalus.service"
    ];

    sops.secrets."vercel-api-token" = lib.mkIf haveVercel {
      sopsFile = vercelVault;
      format = "binary";
      restartUnits = [
        "daedalus-dashboard-keys.service"
        "podman-app-daedalus.service"
      ];
    };

    systemd.services."daedalus-dashboard-keys" = mkSecretRender {
      description = "Render the Cloudflare and Vercel tokens daedalus's app reads";
      gates = [ "podman-app-daedalus.service" ];
      dir = "/run/daedalus-dashboard";
      file = "/run/daedalus-dashboard/env";
      prep = lib.concatStringsSep "\n" (
        [
          # The box's one Cloudflare API token, from its single encrypted
          # home (site/vault, rendered by platform/site.nix). It carries
          # every scope daedalus reads with — Zone:Read + DNS for the domain
          # picker and the DNS panel, the tunnel connector's Read for the
          # tunnel panels — and DNS edit for lego and route-sync; daedalus
          # only ever GETs with it. The GitHub reads use the App's
          # installation token (GITHUB_TOKEN_PATH), not a key here.
          "CF_TOKEN=$(grep -m1 '^CF_DNS_API_TOKEN=' ${config.fleet.cloudflare.tokenEnvFile} | cut -d= -f2- | tr -d '\"' || true)"
        ]
        ++ lib.optional haveVercel "VERCEL_TOKEN=$(tr -d '\\n' < ${
          config.sops.secrets."vercel-api-token".path
        } || true)"
      );
      content = lib.concatStringsSep "\n" (
        [ "DASH_CF_API_TOKEN=\${CF_TOKEN}" ]
        ++ lib.optional haveVercel "DASH_VERCEL_API_TOKEN=\${VERCEL_TOKEN}"
      );
      # Each read above tolerates a missing key (`|| true`).
      optional = [ "CF_TOKEN" ] ++ lib.optional haveVercel "VERCEL_TOKEN";
    };
  };
}
