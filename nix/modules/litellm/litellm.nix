# litellm — LLM gateway. Its database lives on the shared app-db
# cluster (the app-db module); the container joins app-db-net to dial `pg`
# and traefik-net so traefik dials `http://litellm:4000` — no host port.
#
# LiteLLM proxies LAN/cloud LLM endpoints behind one OpenAI-compatible
# API. The model servers are the providers daedalus knows: Lemonade on each
# provider machine is the official install managed by that machine's
# daedalus agent (version, update, start/stop from AI › Providers), and
# daedalus syncs a route per offered model into LiteLLM's model table
# (the host's config.yaml, `configFile`, says how).
#
# LITELLM_SALT_KEY (env.sops, since 2026-10-02) is PERMANENT: LiteLLM
# encrypts every DB-stored secret (the daedalus-synced model routes'
# litellm_params, MCP/user credentials, credentials table, DB env vars)
# with it, and without one it falls back to the master key — which is how
# a July master-key rotation orphaned a route's ciphertext. Never change
# or drop it: every encrypted row becomes undecryptable. Rotating the
# MASTER key is now just env.sops + restarts (renders below); virtual keys
# are stored hashed and vector-store params in plaintext, so neither
# depends on either key. Introduced by POST /key/regenerate {key: <master>,
# new_master_key: <salt>} — LiteLLM's re-encrypt path — run against the
# old container, then a restart with the salt in its env.
#
# Admin UI login is Pocket ID SSO (auto-redirect). The break-glass is a
# DATABASE user, `breakglass` (role proxy_admin), whose password is
# UI_BREAKGLASS_PASSWORD in env.sops, converged by
# litellm-breakglass-sync.service below. Sign in at
# https://<host>/fallback/login (a server-rendered form the SSO
# auto-redirect does not touch) with username `breakglass`. LiteLLM's
# env-credential login (UI_USERNAME/UI_PASSWORD, or `admin` + the master
# key when those are unset) is OFF — `disable_env_credential_login` in
# the host's config.yaml, which gates only that UI login path: master-key and
# virtual-key Bearer auth on the API are untouched. Rotate: `sops
# env.sops`, rebuild, `systemctl restart litellm-breakglass-sync`.
#
# Note: `docker.litellm.ai` is sinkholed by
# pi-hole — use `ghcr.io/berriai/litellm:v1.113.2` instead.

#
# The host brings:
#   fleet.modules.litellm.enable        the switch (default off, as every catalog module)
#   fleet.modules.litellm.configFile    the gateway's config.yaml (model policy)
#   fleet.modules.litellm.proxyAdminId  optional: the SSO user made proxy_admin
#   fleet.modules.litellm.edge          the resource server in front of the published MCP
#                                       paths (required once one server is published)
#   fleet.networkRuns.litellm.priority  optional: the order of the bridges others attach
#   fleet.services.gatewayClients/connectors  the keys and MCP servers its own apps need
#   fleet.images.{litellm,searxng}      the digest-pinned images
#   site/vault/modules/litellm/env.sops LITELLM_MASTER_KEY, LITELLM_SALT_KEY,
#                                       UI_BREAKGLASS_PASSWORD, provider and MCP tokens
{
  config,
  lib,
  pkgs,
  mkDotenvSecret,
  enginePath,
  mkRootlessContainer,
  mkSecretRender,
  ...
}:

let
  gateway = import (enginePath + "/providers/litellm") { inherit pkgs mkRootlessContainer; };
in

{
  options.fleet.modules.litellm = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "The LLM gateway (LiteLLM), its virtual keys, the MCP registry it fronts, and SearXNG.";
    };

    configFile = lib.mkOption {
      type = lib.types.path;
      example = lib.literalExpression "./litellm/config.yaml";
      description = ''
        The gateway's config.yaml: the model policy (semantic aliases, the
        search tool, `disable_env_credential_login`, any vector store). The
        host's own file; read with readFile, and the `mcp_servers:` block
        rendered from `fleet.services.connectors` is appended to it.
      '';
    };

    proxyAdminId = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "alice";
      description = ''
        The identity-provider user id LiteLLM promotes to proxy_admin
        (PROXY_ADMIN_ID). Without one, every SSO sign-in lands as
        internal_user_viewer and the UI shows no keys or models.
      '';
    };

    edge = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.submodule {
          options = {
            service = lib.mkOption {
              type = lib.types.str;
              description = "Traefik service name of the container that authenticates the published MCP paths.";
            };
            url = lib.mkOption {
              type = lib.types.str;
              example = "http://mcp-auth:8080";
              description = "Where traefik dials it.";
            };
          };
        }
      );
      default = null;
      description = ''
        The resource server in front of the published MCP paths
        (`fleet.services.connectors.<n>.exposeRemotely`): the tunnel route
        sends every published path to it, never to the gateway itself.
        Required as soon as one server is published; the host provides it.
      '';
    };
  };

  config = lib.mkIf config.fleet.modules.litellm.enable {
    fleet.daedalus.metricInputs."ai.gateway.metrics" = "GATEWAY_METRICS";
    # Where every app with `litellm.enable` reaches the gateway.
    fleet.litellmBaseUrl = "http://litellm:4000";

    # LITELLM_MASTER_KEY, LITELLM_SALT_KEY, the break-glass password and
    # provider/MCP tokens: sops-encrypted env.sops, decrypted to
    # /run/secrets/litellm-env. Edit with
    # `sops env.sops`. DATABASE_URL comes from the app-db-generated env
    # file, not from here.
    sops.secrets."litellm-env" = mkDotenvSecret (config.fleet.site.moduleVault + "/litellm/env.sops");

    # Prometheus scrapes litellm's /metrics with a Bearer token that IS the
    # LITELLM_MASTER_KEY. `credentials_file` wants a file holding ONLY the
    # token, but env.sops is a full dotenv — so litellm-prom-token.service
    # extracts just the token from the already-decrypted /run/secrets/litellm-env
    # at boot and writes it to /run/litellm-prom-token/token. Same
    # activation-render idiom as app-db's app-db-exporter-env.
    #
    # The key has ONE encrypted source of truth (env.sops); every other
    # consumer (this token file, daedalus's LITELLM_API_KEY) is rendered
    # from it at boot — rotation touches only env.sops.
    # Gates prometheus: podman bind-mounts the token file at container start.
    systemd.services."litellm-prom-token" = mkSecretRender {
      description = "Render litellm master key as a bare bearer token for the prometheus scrape";
      gates = [ "podman-prometheus.service" ];
      dir = "/run/litellm-prom-token";
      file = "/run/litellm-prom-token/token";
      prep = "TOKEN=$(grep '^LITELLM_MASTER_KEY=' /run/secrets/litellm-env | head -1 | cut -d= -f2-)";
      content = "$TOKEN";
    };

    # This stack owns the token; it contributes the mount to prometheus
    # itself (list-merge with monitoring.nix's volumes) instead of
    # monitoring hardcoding a path into another stack's /run dir. The DIR
    # is mounted (not the file) so a re-render/rotation is picked up
    # without a prometheus restart — a single-file bind pins the old
    # inode until the container restarts. Gated on monitoring's switch: a
    # volume on a container nobody declares is an eval error, not a no-op.
    virtualisation.oci-containers.containers.prometheus =
      lib.mkIf config.fleet.modules.monitoring.enable
        {
          volumes = [ "/run/litellm-prom-token:/run/secrets/litellm-prom-token:ro" ];
        };

    # The same key, for the control plane's AI page — rendered HERE, by the
    # stack that owns it, as the one variable the engine reads
    # (LITELLM_API_KEY). Adding env.sops itself to daedalus's env files would
    # work, but that file is a full dotenv — UI credentials, the SSO client
    # id/secret — and none of it belongs in that container. Rotation still
    # touches only site/vault/modules/litellm/env.sops. Not /run/app-daedalus: that is the
    # container unit's RuntimeDirectory, wiped when the container stops.
    fleet.dashboard.litellm.envFiles = [ "/run/litellm-daedalus/env" ];
    # The controller's gateway sync (6.3.4) reads the same file: one source,
    # the power Node's sync already holds, moved rather than widened.
    fleet.daedalus.gatewayUrl = "https://${config.fleet.webApps.litellm.hostname}";
    fleet.daedalus.gatewayKeyFile = lib.mkIf config.fleet.modules.daedalus.enable "/run/litellm-daedalus/env";
    systemd.services.litellm-daedalus-key =
      lib.mkIf config.fleet.modules.daedalus.enable
        (mkSecretRender {
          description = "Render the litellm master key as daedalus's LITELLM_API_KEY";
          gates = [
            "podman-app-daedalus.service"
            "daedalus-controller.service"
          ];
          dir = "/run/litellm-daedalus";
          file = "/run/litellm-daedalus/env";
          prep = "KEY=$(grep '^LITELLM_MASTER_KEY=' ${
            config.sops.secrets."litellm-env".path
          } | head -1 | cut -d= -f2-)";
          content = "LITELLM_API_KEY=$KEY";
        });

    # Several modules attach bridges to this container; the order of its
    # routes is the host's (`fleet.networkRuns.litellm.priority`).
    fleet.networkRuns.litellm.attachments = [
      "app-db"
      "traefik"
      "websearch" # dial searxng:8080 for the search_tool + interception
    ];

    # Database on the shared app-db cluster: role + db + env file with
    # DATABASE_URL, materialized by app-db-litellm-bootstrap.service
    # (see the app-db module).
    fleet.appDatabases.litellm.consumers = [ "litellm" ];

    # Pocket ID client — id `litellm`, secret generated on the box,
    # rendered into the container as the
    # GENERIC_* pair. PKCE stays off: litellm's GENERIC SSO sends no
    # code_challenge, which is also what makes AUTO_REDIRECT safe.
    fleet.ssoClients.litellm = {
      displayName = "LiteLLM";
      description = "OpenAI-compatible LLM gateway";
      launchURL = "https://${config.fleet.webApps.litellm.hostname}/ui";
      callbackURLs = [ "https://${config.fleet.webApps.litellm.hostname}/sso/callback" ];
      logoutCallbackURLs = [ "https://${config.fleet.webApps.litellm.hostname}/sso/callback" ];
      pkce = false;
      consumers = [ "litellm" ];
      consumerEnv = {
        id = "GENERIC_CLIENT_ID";
        secret = "GENERIC_CLIENT_SECRET";
      };
    };

    fleet.webApps.litellm = {
      serviceName = "litellm";
      port = 4000;
    };

    # The break-glass admin (header). Same shape as litellm-keys-sync
    # (keys.nix): a oneshot that runs the converge inside the container
    # against 127.0.0.1:4000, secrets passed as value-less `-e`
    # passthroughs, retried until the gateway answers.
    systemd.services.litellm-breakglass-sync = {
      description = "Converge the LiteLLM break-glass admin user";
      after = [ "podman-litellm.service" ];
      requires = [ "podman-litellm.service" ];
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        Restart = "on-failure";
        RestartSec = "20s";
        User = config.fleet.operator.user;
        Group = config.fleet.operator.group;
        Environment = [
          "HOME=${config.fleet.operator.home}"
          "XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir}"
        ];
        ExecStart = lib.getExe (
          pkgs.writeShellApplication {
            name = "litellm-breakglass-sync";
            runtimeInputs = [
              pkgs.coreutils
              pkgs.gnugrep
              pkgs.podman
            ];
            text = ''
              ENV=${config.sops.secrets."litellm-env".path}
              LITELLM_MASTER=$(grep '^LITELLM_MASTER_KEY=' "$ENV" | head -1 | cut -d= -f2-)
              BREAKGLASS_PASSWORD=$(grep '^UI_BREAKGLASS_PASSWORD=' "$ENV" | head -1 | cut -d= -f2-)
              [ -n "$LITELLM_MASTER" ] || { echo "LITELLM_MASTER_KEY missing" >&2; exit 1; }
              [ -n "$BREAKGLASS_PASSWORD" ] || { echo "UI_BREAKGLASS_PASSWORD missing" >&2; exit 1; }
              export LITELLM_MASTER BREAKGLASS_PASSWORD
              podman exec -i -e LITELLM_MASTER -e BREAKGLASS_PASSWORD \
                litellm python3 - < ${./assets/sync-breakglass.py}
            '';
          }
        );
      };
      unitConfig = {
        StartLimitBurst = 10;
        StartLimitIntervalSec = 600;
      };
    };
    # Without it, a failed converge is silent until the day it is needed.
    fleet.monitoredJobs."litellm-breakglass-sync" = { };

    # LiteLLM's MCP gateway lets one virtual key hold 8 list-changed
    # listeners at a time (`max_per_caller` in its subscriptions.py, hard-coded,
    # no setting). Every MCP session asks for one, so the `claude` key (14
    # servers behind the edge) and `claude-code` (every session on this box) go
    # past it all day, and each refusal prints a 49-line exception-group
    # traceback: 875 of them on 2026-11-24, 73% of this container's lines.
    # Nothing fails: the tool calls answer, only the list-changed push for that
    # session is missing. Not reported upstream as of that date.
    #
    # The rule names this traceback's own frames and the bare gutter lines
    # (carets, brackets, rules), all behind the `|`/`+` gutter of an exception
    # group, so an ordinary traceback is untouched and another exception group
    # keeps its own frames and its last line (checked against that day's log:
    # the two upstream ReadError/ConnectError groups stay readable).
    #
    # DELETE THIS when LiteLLM makes the cap configurable or logs the refusal
    # in one line. loki_process_dropped_lines_total{reason=…} keeps the count.
    fleet.logDrops.litellm-mcp-subscription-cap = {
      selector = "{container=\"litellm\"}";
      expression =
        "^\\s*[|+].*("
        + "Caller subscription limit reached"
        + "|in (legacy_session|legacy_notifications|_legacy_listener|_capacity|_log_sdk_rejection|finish_scope_response|_on_notify|_inner|_run_coro|__aenter__|__aexit__|__call__|start)\\s*$"
        + "|legacy_session\\(|entry\\.handler\\(|await call\\(ctx\\)|call_next\\(|create_task_group\\(\\) as group"
        + "|BaseExceptionGroup|unhandled errors in a TaskGroup|\\) from None\\s*$|group\\.start\\(\\s*$|await future\\s*$|await self\\._coro\\s*$"
        + "|_capacity\\(authorization\\.owner\\)|anext\\(self\\.gen\\)|\\.\\.\\.<5 lines>\\.\\.\\.|Traceback \\(most recent call last\\):\\s*$"
        + ")"
        + "|^\\s*[|+][\\s~^)+1-]*$"
        + "|notification handler for 'notifications/initialized' raised";
      reason = "litellm_mcp_subscription_cap";
    };

    # Prometheus on traefik-net scrapes by container DNS.
    fleet.prometheusScrapes = [
      {
        job_name = "litellm";
        # litellm serves the collector at /metrics/ and 307s the bare path,
        # so the default /metrics costs a redirect round-trip and two access
        # log lines on every scrape.
        metrics_path = "/metrics/";
        authorization = {
          type = "Bearer";
          credentials_file = "/run/secrets/litellm-prom-token/token";
        };
        static_configs = [ { targets = [ "litellm:4000" ]; } ];
      }
    ];

    # Merged "AI" dashboard: LiteLLM gateway panels + Open WebUI OTel
    # panels in one board (uid s2-ai), filed under the "AI" folder.
    fleet.grafanaDashboardsByFolder."AI".ai = builtins.readFile ./assets/dashboard.json;

    virtualisation.oci-containers.containers.litellm = gateway {
      image = config.fleet.images.litellm;
      settings = builtins.readFile config.fleet.modules.litellm.configFile;
      connectors = config.fleet.mcpConfigYaml;

      environment = {
        # Pocket ID SSO for the admin UI (free ≤5 users).
        # GENERIC_CLIENT_ID/SECRET ride env.sops. The OpenAI-compatible
        # API keeps Bearer virtual-key auth — SSO only changes the UI.
        PROXY_BASE_URL = "https://${config.fleet.webApps.litellm.hostname}";
        GENERIC_AUTHORIZATION_ENDPOINT = "${config.fleet.sso.issuerUrl}/authorize";
        GENERIC_TOKEN_ENDPOINT = "${config.fleet.sso.issuerUrl}/api/oidc/token";
        GENERIC_USERINFO_ENDPOINT = "${config.fleet.sso.issuerUrl}/api/oidc/userinfo";
        # PKCE is disabled on the Pocket ID client (litellm's GENERIC SSO
        # sends no code_challenge), which makes the auto-redirect safe.
        AUTO_REDIRECT_UI_LOGIN_TO_SSO = "true";
        STORE_MODEL_IN_DB = "True";
      }
      # The SSO user_id litellm promotes to proxy_admin in its UserTable —
      # without it, SSO logins land as internal_user_viewer and the UI shows
      # no keys/models (docs/proxy/admin_ui_sso).
      // lib.optionalAttrs (config.fleet.modules.litellm.proxyAdminId != null) {
        PROXY_ADMIN_ID = config.fleet.modules.litellm.proxyAdminId;
      };

      # LITELLM_MASTER_KEY, the salt and provider/MCP tokens from sops;
      # DATABASE_URL (+ POSTGRES_*) from the app-db bootstrap env.
      # Later files win on key collisions.
      environmentFiles = [
        config.sops.secrets."litellm-env".path
        config.fleet.appDatabases.litellm.envFile
      ];

    };
  };
}
