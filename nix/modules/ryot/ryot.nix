# ryot — a self-hosted tracker for what you watch, play and read
# (IgnisDa/ryot, GPL-3.0). Movies, shows, anime, manga, games, books, music,
# podcasts and visual novels: each title with a status, ratings, reviews, a
# dated entry for every watch, and collections (the Watchlist among them). It
# logs anything, whether it was watched on Jellyfin, at a cinema or on
# Netflix. Seerr is the other half: Seerr gets a title into the house, Ryot
# records what was thought of it.
#
# One container on traefik-net (traefik dials http://ryot:8000) and
# app-db-net (its database on the shared cluster). LAN-only. Stateless
# beyond the database: no bind mounts, nothing under stateRoot. Inside the
# image, Caddy on :8000 fronts the React frontend (:3000) and the Rust
# backend (:5000, under /backend), started together by `concurrently`.
#
# ── the version is a tag, not a release ────────────────────────────────
#
# Ryot's GitHub Releases stop at v10.5.0, but the tags (and images) go on:
# 10.5.x carries the security fixes, among them an unauthenticated
# registration that made the caller an admin (GHSA-8m64-3w7v-9wfq, fixed in
# 10.5.2) and the cross-tenant collection advisories of 2026-11-01 (fixed in
# 10.5.6). Read the tag list, not the release list, before an update. A v11
# is a rewrite in TypeScript (the `ultra-rewrite` branch); its upgrade
# migrates the database on start, but the GraphQL API changes with it.
#
# ── sign-in: two Pocket ID clients ─────────────────────────────────────
#
# The hostname is behind the forward-auth gate (`auth = "oidc"`, client
# `ryot`), AND Ryot signs its users in with OIDC itself (client `ryot-app`).
# The gate is there because of that advisory list: the GraphQL API at
# /backend/graphql serves every operation, and with the gate in front only a
# signed-in household member's browser reaches it. Containers that talk to
# Ryot (Jellyfin's webhook, an MCP server) dial ryot:8000 over a bridge and
# never meet the gate. Behind it, Ryot's own sign-in redirects to Pocket ID,
# which already has the session, so it costs a redirect and no second
# passkey.
#
#   - USERS_DISABLE_LOCAL_AUTH: no passwords at all; /auth goes straight to
#     Pocket ID. `/auth?autoOidcLaunch=false` shows the page anyway.
#   - USERS_ALLOW_REGISTRATION stays on, because a first OIDC sign-in IS a
#     registration (register_user refuses it otherwise). Who may register is
#     the IdP's decision: both clients allow the authGroups setting's groups only.
#   - The FIRST account to register becomes Ryot's admin.
#   - A discovery consumer: Ryot builds its "is OIDC on" flag once and
#     caches it, so a start before Pocket ID answers would hide the sign-in
#     button until the cache expired.
#
# SERVER_ADMIN_ACCESS_TOKEN (required by Ryot, used for admin operations) is
# minted on the box under fleet.machineState by ryot-admin-token. Rotate by
# deleting <machineState>/ryot/admin.env and restarting podman-ryot.
#
# ── providers, and their keys ──────────────────────────────────────────
#
# Anime and manga (AniList), books (Open Library) and music (YouTube Music,
# MusicBrainz) need no key. Movies and shows need a TMDB "API Read Access
# Token" (free, themoviedb.org › Settings › API). Games need a Twitch
# application's id and secret (free, the Twitch developer console › Register Your
# Application, OAuth redirect http://localhost, category "Application
# Integration"). Spotify, as a third music catalog, needs a Spotify developer
# app's id and secret (MUSIC_SPOTIFY_CLIENT_ID, MUSIC_SPOTIFY_CLIENT_SECRET;
# the app's owner must have Premium, and Ryot never uses its redirect URI).
# They live in ./env.sops, which is optional: without it Ryot runs with those
# trackers off. Write it without the values touching scrollback:
#
#   cd <config repo> && read -rsp 'tmdb read token: ' T && echo \
#     && read -rp 'twitch client id: ' I && read -rsp 'twitch secret: ' S && echo \
#     && printf 'MOVIES_AND_SHOWS_TMDB_ACCESS_TOKEN=%s\nVIDEO_GAMES_TWITCH_CLIENT_ID=%s\nVIDEO_GAMES_TWITCH_CLIENT_SECRET=%s\n' "$T" "$I" "$S" \
#      | nix shell nixpkgs#sops -c sops -e --input-type dotenv --output-type dotenv \
#          --filename-override site/vault/modules/ryot/env.sops /dev/stdin > site/vault/modules/ryot/env.sops \
#     && unset T I S && git add site/vault/modules/ryot/env.sops
#
# then rebuild. A later edit (`sops --input-type dotenv --output-type dotenv
# site/vault/modules/ryot/env.sops`, as the operator) takes effect at the rebuild: the
# secret's restartUnits restarts the container, which reads it at start.
#
# Books also use Hardcover when the host names a token file
# (hardcoverTokenFile): the one copy, rendered here as BOOKS_HARDCOVER_API_KEY (Ryot sends the value as the
# whole Authorization header, so the render makes sure it starts with
# `Bearer `). The books imported from Hardcover are identified by their
# Hardcover ids, so this is what looks them up and refreshes them. Ryot is
# the token's only reader, and the key is read-only.
#
# Mail (notifications: a new episode out, a release date reached) goes out
# through the box's one relay identity, fleet.mail: the relay
# password rendered from the shared platform/mail secret. Ryot speaks
# implicit TLS (lettre's relay, port 465) to the relay host. Which events
# mail is a per-user setting (Settings › Notifications); the email platform
# itself is converged by integrations.nix.
#
# Telemetry is off (DISABLE_TELEMETRY): the image ships an Umami script URL
# the frontend would otherwise load in every browser. Pro features (taste
# recommendations, collection reordering, pushing progress to Jellyfin) need
# SERVER_PRO_KEY; without one Ryot never calls its licence server.

{
  config,
  appRun,
  lib,
  pkgs,
  mkDotenvSecret,
  mkRootlessContainer,
  mkSecretRender,
  ...
}:

let
  inherit (config.fleet.webApps.ryot) hostname;

  image = config.fleet.images.${config.fleet.moduleDefinitions.ryot.components.ryot.pin};
  # For Media › Ryot: the tag, read out of the pin above so the two cannot
  # disagree.
  version = lib.removePrefix "v" (lib.head (builtins.match "[^:]+:([^@]+)@.*" image));

  hasProviderKeys = builtins.pathExists (config.fleet.site.moduleVault + "/ryot/env.sops");

  adminTokenFile = "${config.fleet.machineState}/ryot/admin.env";
  mintAdminToken = pkgs.writeShellApplication {
    name = "ryot-admin-token";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.openssl
    ];
    text = ''
      FILE=${lib.escapeShellArg adminTokenFile}
      OWNER=${lib.escapeShellArg config.fleet.operator.user}
      GROUP=${lib.escapeShellArg config.fleet.operator.group}
      ${builtins.readFile ./assets/admin-token.sh}
    '';
  };

  smtpDir = "/run/ryot-smtp";
  smtpEnv = "${smtpDir}/env";

  inherit (config.fleet.modules.ryot) hardcoverTokenFile;
  hardcoverDir = "/run/ryot-hardcover";
  hardcoverEnv = "${hardcoverDir}/env";

  household = config.fleet.modules.ryot.authGroups;
in
{
  options.fleet.modules.ryot.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Ryot — tracker for movies, shows, anime, games and books.";
  };
  options.fleet.modules.ryot.authGroups = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ "admins" ];
    description = "Identity-provider groups allowed through the login gate and into Ryot's own sign-in client.";
  };
  options.fleet.modules.ryot.hardcoverTokenFile = lib.mkOption {
    type = lib.types.nullOr lib.types.str;
    default = null;
    description = "A dotenv file holding HARDCOVER_API_TOKEN, a read-only Hardcover key. When set, Ryot looks books up on Hardcover with it; null leaves Hardcover off.";
  };
  config = lib.mkIf config.fleet.modules.ryot.enable (
    lib.mkMerge [
      {
        # Multiple modules contribute bridges. Keep the deployed route order.
        fleet.networkRuns.ryot.priority = [
          "ryot"
          "traefik"
          "app-db"
          "intercept"
        ];
        fleet.networkRuns.ryot.attachments = [
          "traefik"
          "app-db"
        ];

        # Its first migration creates uuid-ossp and pg_trgm itself: both are
        # trusted extensions, which a database's owner may create, so
        # `extensions` stays empty (and could not name uuid-ossp anyway).
        fleet.appDatabases.ryot.consumers = [ "ryot" ];

        fleet.webApps.ryot = {
          serviceName = config.fleet.moduleDefinitions.ryot.native.routes.ryot.run;
          port = config.fleet.moduleDefinitions.ryot.native.routes.ryot.port;
          auth = "oidc";
          authGroups = household;
          # Caddy's /health includes the backend's /backend/config, so it
          # fails when the backend is down: a probe of Ryot, not of Caddy.
          healthPath = config.fleet.moduleDefinitions.ryot.native.routes.ryot.probe;
          # The PWA's manifest and icons, fetched without the gate's cookie
          # (traefik-publishing rule). The favicons load from GitHub.
          authBypassRule = "PathPrefix(`/icons/`) || Path(`/manifest.json`)";
        };

        fleet.sso.discoveryConsumers = [ "ryot" ];

        # The gate's client (derived from the webApp): its consent copy, and
        # the logo both clients show (custom/sso-logos/ryot.png).
        fleet.ssoClients.ryot = {
          displayName = "Ryot";
          description = "What you watch, play and read";
        };

        # Ryot's own sign-in. No launchURL: My Apps opens Ryot through the
        # gate's client.
        fleet.ssoClients.ryot-app = {
          displayName = "Ryot sign-in";
          description = "Signs you in to your Ryot account";
          allowedGroups = household;
          callbackURLs = [ "https://${hostname}/api/auth" ];
          logoutCallbackURLs = [ "https://${hostname}" ];
          inherit (config.fleet.ssoClients.ryot) logo;
          consumers = [ "ryot" ];
          consumerEnv.secret = "SERVER_OIDC_CLIENT_SECRET";
        };

        fleet.logStacks.ryot = [ "ryot" ];

        # Its outbound HTTP(S) (TMDB, AniList, Open Library, IGDB, Hardcover,
        # Pocket ID, Radarr/Sonarr) goes through the intercept proxy
        # (stacks/intercept), where Network › Intercept shows it.
        fleet.intercept.tenants.ryot.note = "every metadata provider it calls, to watch and later mock";

        # Media › Ryot shows this beside the release list.
        fleet.dashboard.ryot.env.RYOT_VERSION = version;

        systemd.services.ryot-admin-token = {
          description = "Generate Ryot's admin access token";
          before = [ "podman-ryot.service" ];
          wantedBy = [
            "podman-ryot.service"
            "multi-user.target"
          ];
          after = [ "local-fs.target" ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            ExecStart = lib.getExe mintAdminToken;
          };
        };

        virtualisation.oci-containers.containers.ryot = mkRootlessContainer {
          inherit image;

          environment = (appRun "ryot" "ryot").environment // {
            SERVER_PRO_KEY = "test-env-var";
            FRONTEND_URL = "https://${hostname}";
            SERVER_OIDC_ISSUER_URL = config.fleet.sso.issuerUrl;
            USERS_DISABLE_LOCAL_AUTH = "true";
            USERS_ALLOW_REGISTRATION = "true";
            SERVER_SMTP_SERVER = config.fleet.mail.smtpHost;
            SERVER_SMTP_USER = config.fleet.mail.sender;
            SERVER_SMTP_MAILBOX = "Ryot <${config.fleet.mail.sender}>";
          };

          # DATABASE_URL from the app-db bootstrap; the admin token; the relay
          # password; the provider keys when there are any.
          environmentFiles = [
            config.fleet.appDatabases.ryot.envFile
            adminTokenFile
            smtpEnv
          ]
          ++ lib.optional hasProviderKeys config.sops.secrets."ryot-env".path;
        };

        systemd.services.ryot-smtp-env = mkSecretRender {
          description = "Render ryot's SMTP password from the shared mail relay secret";
          gates = [ "podman-ryot.service" ];
          dir = smtpDir;
          file = smtpEnv;
          prep = ''
            SMTP_PASSWORD=$(cat ${config.sops.secrets."mail-relay-password".path})
          '';
          content = ''
            SERVER_SMTP_PASSWORD=$SMTP_PASSWORD
          '';
        };
        systemd.tmpfiles.rules = [
          "d ${smtpDir} 0755 ${config.fleet.operator.user} ${config.fleet.operator.group} -"
        ];
      }

      (lib.mkIf hasProviderKeys {
        sops.secrets."ryot-env" = (mkDotenvSecret (config.fleet.site.moduleVault + "/ryot/env.sops")) // {
          restartUnits = [ "podman-ryot.service" ];
        };
      })

      (lib.mkIf (hardcoverTokenFile != null) {
        # The dir must exist before the render's sandbox is set up (its
        # ReadWritePaths), as for every secret render.
        systemd.tmpfiles.rules = [
          "d ${hardcoverDir} 0755 ${config.fleet.operator.user} ${config.fleet.operator.group} -"
        ];
        systemd.services.ryot-hardcover-token = mkSecretRender {
          description = "Render the Hardcover token for ryot";
          gates = [ "podman-ryot.service" ];
          dir = hardcoverDir;
          file = hardcoverEnv;
          prep = ''
            TOKEN=$(grep '^HARDCOVER_API_TOKEN=' ${hardcoverTokenFile} | head -1 | cut -d= -f2-)
            TOKEN=''${TOKEN#Bearer }
          '';
          content = ''
            BOOKS_HARDCOVER_API_KEY=Bearer $TOKEN
          '';
        };
        virtualisation.oci-containers.containers.ryot.environmentFiles = [ hardcoverEnv ];
      })
    ]
  );
}
