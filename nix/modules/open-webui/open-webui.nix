# open-webui — ChatGPT-style frontend for the local models behind
# LiteLLM. Its database lives on the shared app-db cluster (role/db
# `open-webui`); the container joins:
#   - app-db-net    → dial `pg` for chats/settings
#   - traefik-net   → traefik dials `http://open-webui:8080`, AND
#                     open-webui dials `http://litellm:4000` (LLM + STT)
#   - websearch-net → shared bridge to searxng (now owned by the litellm
#                     stack; OWU is one of its two consumers)
#
# Capabilities wired here:
#   - Chat/vision   → LiteLLM `smart` (vision + tool-calling); `uncensored`
#                     beside it in the picker
#   - Audio (STT)   → LiteLLM `stt`, speech out `tts`
#   - PDF/RAG       → embeddings via LiteLLM `embeddings` (1024-dim) +
#                     LiteLLM `reranking`; vectors
#                     stored in pgvector on the shared cluster (Open
#                     WebUI's own tables in the open_webui db).
#   - Web search    → SearXNG (searxng:8080, JSON API). The container
#                     lives in the litellm stack (the gateway owns the
#                     web-search capability); OWU dials it directly over
#                     the shared `websearch` bridge.
#
# SSO: native OIDC against Pocket ID. The client is declarative
# (fleet.ssoClients.open-webui below); its creds are rendered in as
# OAUTH_CLIENT_ID/SECRET. Local password login stays as break-glass;
# new accounts are SSO-only, merged by email.
#
# Secrets:
#   - WEBUI_SECRET_KEY → machine-generated on first boot into secrets/
#     (gitignored). Rotate = delete file + rebuild. (SEARXNG_SECRET moved
#     to the litellm stack along with the searxng container.)
#   - OPENAI_API_KEY (and the five other names the image reads for the
#     same credential) → its OWN virtual key at the gateway, declared as
#     fleet.services.gatewayClients.open-webui and generated on the box. It used to
#     be the LiteLLM MASTER key, which is the admin credential — a chat
#     UI holding the thing that mints keys and reads every caller's
#     ledger. The switch also makes this app nameable in the gateway's
#     own ledger instead of anonymous inside `master key`.

{
  config,
  appRun,
  lib,
  pkgs,
  mkRootlessContainer,
  mkSecretRender,
  ...
}:

let
  # ai/ group, beside litellm (the gateway it fronts).
  dataDir = "${config.fleet.stateRoot}/ai/open-webui/data";
  secretsDir = "${config.fleet.stateRoot}/ai/open-webui/secrets";
  webuiSecretFile = "${secretsDir}/webui-env";
  litellmKeyFile = "/run/open-webui-litellm/env";

  # The gateway's MCP servers the chat connects to, by their fleet.services.connectors
  # alias. Only those the box declares count, so the stack behind one can be
  # switched off: it drops out of the key's grant and the tool-server list
  # together instead of failing eval. The price is that a misspelt alias
  # vanishes quietly — check the Tools list after adding one. Getbased grants
  # itself to this key (the getbased module's mcp.nix) but has no connection here;
  # adding one would put the health record in reach of every Pocket ID
  # account, since any of them may use this chat.
  toolServers = lib.filter (alias: config.fleet.services.connectors ? ${alias}) [
    "TickTick"
    "Grocy"
    "Yazio"
    "Wealthfolio"
    "Hevy"
  ];
  # `$KEY` is expanded by the render below, so the key stays out of the store.
  toolServerConnections = builtins.toJSON (
    map (alias: {
      type = "mcp";
      url = "http://litellm:4000/${alias}/mcp";
      spec_type = "url";
      spec = "";
      path = "openapi.json";
      auth_type = "bearer";
      key = "$KEY";
      config = {
        enable = true;
        function_name_filter_list = "";
        access_grants = [ ];
      };
      info = {
        id = lib.toLower alias;
        name = alias;
        inherit (config.fleet.services.connectors.${alias}) description;
      };
    }) toolServers
  );
in
{
  options.fleet.modules.open-webui.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Open WebUI — the chat frontend for the models behind LiteLLM.";
  };
  options.fleet.modules.open-webui.authGroups = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ "admins" ];
    description = "Identity-provider groups its sign-in client admits; an empty list admits every account.";
  };
  config = lib.mkIf config.fleet.modules.open-webui.enable {
    # The read-only credentials the control plane reads this stack with
    # (site/vault/modules/daedalus/service-keys.sops, rendered by its dashboard-keys unit).
    fleet.dashboard.open-webui.serviceKeys = [ "OPENWEBUI_KEY" ];

    fleet.networkRuns.open-webui.attachments = [
      "app-db"
      "traefik"
      "websearch" # dial searxng:8080 (searxng lives in the litellm stack)
      "monitoring" # push OTLP metrics to alloy:4317 (the box's collector)
    ];

    fleet.statePaths."${dataDir}".uid = 0; # container root → the operator

    # Its own virtual key at the gateway, generated on the box and
    # converged into litellm by the litellm module's keys.nix.
    #
    # It replaces the master key, which is the ADMIN credential: a chat UI
    # holding the thing that mints keys and reads every caller's ledger was
    # a privilege grant nobody chose. It is also why the dashboard's caller
    # list showed one row reaching seven models — every consumer configured
    # with the master key is indistinguishable from every other.
    #
    # `models` stays unrestricted because this consumer legitimately uses
    # the whole gateway — chat, embeddings, reranking, transcription,
    # speech and images are all one product here, and the list would be a
    # list of everything. The tool permissions are NOT optional: a virtual
    # key reaches no MCP server by default, and `tools/list` answers that
    # with an empty array rather than an error, so leaving them out
    # produces a chat window whose tools have quietly disappeared.
    fleet.services.gatewayClients.open-webui = {
      mcpServers = toolServers;
      searchTools = [ "searxng" ];
      consumers = [ "open-webui" ];
      # One credential, six doors: the image reads a separate variable for
      # chat, transcription, speech, embeddings, images and reranking.
      consumerEnv = [
        "OPENAI_API_KEY"
        "AUDIO_STT_OPENAI_API_KEY"
        "AUDIO_TTS_OPENAI_API_KEY"
        "RAG_OPENAI_API_KEY"
        "IMAGES_OPENAI_API_KEY"
        "RAG_EXTERNAL_RERANKER_API_KEY"
      ];
    };

    # Loki stack label (alloy tags journal lines). searxng's label moved to
    # the litellm stack with its container.
    fleet.logStacks.open-webui = [ "open-webui" ];

    # Postgres role/db `open_webui` (underscore — the bootstrap raw-
    # interpolates the name into ALTER ROLE/GRANT, so no hyphens) + env
    # file with DATABASE_URL, from app-db-open_webui-bootstrap.service.
    # `vector` extension: RAG uses pgvector as its vector store (below),
    # in this same db (PGVECTOR_DB_URL defaults to DATABASE_URL).
    fleet.appDatabases.open_webui = {
      consumers = [ "open-webui" ];
      extensions = [ "vector" ];
    };

    # Pocket ID client — id `open-webui`, secret generated on the box,
    # rendered into the container as the
    # OAUTH_CLIENT_* pair. Restricted to `authGroups`; a host that makes chat
    # every account's front door sets it to the empty list. PKCE off — Open WebUI's OIDC client sends no verifier.
    fleet.ssoClients.open-webui = {
      displayName = "Open WebUI";
      allowedGroups = config.fleet.modules.open-webui.authGroups;
      callbackURLs = [ "https://${config.fleet.webApps.open-webui.hostname}/oauth/oidc/callback" ];
      logoutCallbackURLs = [ "https://${config.fleet.webApps.open-webui.hostname}" ];
      pkce = false;
      consumers = [ "open-webui" ];
      consumerEnv = {
        id = "OAUTH_CLIENT_ID";
        secret = "OAUTH_CLIENT_SECRET";
      };
    };

    fleet.webApps.open-webui = {
      hostname = lib.mkDefault "chat.${config.fleet.baseDomain}";
      serviceName = config.fleet.moduleDefinitions.open-webui.native.routes.open-webui.run;
      port = config.fleet.moduleDefinitions.open-webui.native.routes.open-webui.port;
      healthPath = config.fleet.moduleDefinitions.open-webui.native.routes.open-webui.probe; # gatus probes the real upstream (unauthenticated 200)
    };

    # Machine-generated secrets, born on the box on first boot. Idempotent:
    # each file is created only if missing (delete + rebuild to rotate).
    systemd.services."open-webui-secrets-bootstrap" = {
      description = "Bootstrap open-webui: generate WEBUI_SECRET_KEY on first boot";
      before = [ "podman-open-webui.service" ];
      wantedBy = [ "podman-open-webui.service" ];
      after = [ "local-fs.target" ];
      path = [
        pkgs.openssl
        pkgs.coreutils
      ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        Restart = "on-failure";
        RestartSec = "5s";
      };
      script = ''
        set -eu
        install -d -m 0700 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} "${secretsDir}"
        if [ ! -e "${webuiSecretFile}" ]; then
          install -m 0600 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} /dev/stdin "${webuiSecretFile}" <<EOF
        WEBUI_SECRET_KEY=$(openssl rand -hex 32)
        EOF
        fi
      '';
    };

    # TOOL_SERVER_CONNECTIONS, which is the one shape `consumerEnv` above
    # cannot express: the key is embedded inside a JSON blob rather than
    # standing alone as a variable. So it is rendered here, from the same
    # generated key, read out of the state file the registry exposes.
    #
    # The six plain variables that used to live here are gone — they are
    # `fleet.services.gatewayClients.open-webui.consumerEnv` now, and they carry this
    # app's OWN key rather than the gateway's admin credential.
    systemd.services."open-webui-litellm-key" = mkSecretRender {
      description = "Render the open-webui LiteLLM key into its MCP tool-server connections";
      gates = [ "podman-open-webui.service" ];
      dir = "/run/open-webui-litellm";
      file = litellmKeyFile;
      # After the generator, not after the gateway: the value exists before
      # litellm knows about it, and waiting on convergence would make this
      # app's start depend on the gateway being up.
      after = [ "litellm-key-secrets.service" ];
      wants = [ "litellm-key-secrets.service" ];
      prep = ''
        KEY=$(grep '^${config.fleet.services.gatewayClients.open-webui.envVar}=' ${config.fleet.services.gatewayClients.open-webui.secretsFile} | head -1 | cut -d= -f2-)
        [ -n "$KEY" ] || { echo "open-webui litellm key missing" >&2; exit 1; }
      '';
      # TOOL_SERVER_CONNECTIONS declares the gateway's MCP servers
      # (`toolServers` above) as Open WebUI tool servers DECLARATIVELY. They
      # MUST live here, not the UI: `tool_server.connections` is an env-backed
      # PersistentConfig, so with ENABLE_PERSISTENT_CONFIG=false a UI-added
      # connection is wiped to `[]` on the next restart. LiteLLM serves each
      # at /<alias>/mcp, and the key must be permitted to reach them — the
      # same list is its `mcpServers` above.
      content = ''
        TOOL_SERVER_CONNECTIONS=${toolServerConnections}
      '';
    };

    virtualisation.oci-containers.containers.open-webui = mkRootlessContainer {
      inherit ((appRun "open-webui" "open-webui")) image;

      inherit ((appRun "open-webui" "open-webui")) volumes;

      environment = (appRun "open-webui" "open-webui").environment // {
        WEBUI_URL = "https://${config.fleet.webApps.open-webui.hostname}";

        # Unset, this defaults to `*` and the app warns about it at every
        # start. Only its own origin ever calls the API.
        CORS_ALLOW_ORIGIN = "https://${config.fleet.webApps.open-webui.hostname}";

        # langchain's fetchers warn when unset, and RAG page fetches go out
        # with a default UA that some sites reject.
        USER_AGENT = "${config.networking.hostName}-open-webui";

        # Make env/nix the source of truth for admin config. Without this,
        # Open WebUI's PersistentConfig reads each env-backed setting ONCE
        # on first boot, stores it in the DB, and thereafter ignores env
        # changes (the DB value wins) — so later nix edits silently no-op
        # (hit with ENABLE_LOGIN_FORM). User DATA (chats, knowledge,
        # prompts) is separate and unaffected; only admin settings that
        # have env equivalents become env-authoritative.

        # LLM chat: the gateway. The gateway ALSO exposes non-chat models
        # (stt, tts, embeddings, reranking, image, image-hq, ocr) that the media
        # features below consume — but those must NOT appear in the chat model
        # picker. OPENAI_API_CONFIGS pins the chat connection to an explicit
        # allowlist of just the two chat models. The RAG/AUDIO/IMAGES
        # settings reach their models by their own base-URL config, so this
        # filter doesn't affect them.
        OPENAI_API_BASE_URL = "http://litellm:4000/v1";
        OPENAI_API_CONFIGS = builtins.toJSON {
          "http://litellm:4000/v1" = {
            enable = true;
            model_ids = [
              "smart"
              "uncensored"
            ];
          };
        };
        # No bundled Ollama — LiteLLM is the only backend.

        # Audio in (STT) → gateway `stt` → Lemonade Whisper-Large-v3-Turbo
        # on the GPU (the litellm entry was repointed off a CPU Whisper).
        AUDIO_STT_OPENAI_API_BASE_URL = "http://litellm:4000/v1";

        # Audio out (TTS) → gateway `tts` → Lemonade kokoro.
        AUDIO_TTS_OPENAI_API_BASE_URL = "http://litellm:4000/v1";

        # Web search via SearXNG (searxng:8080, in the litellm stack, over
        # the shared websearch bridge).
        SEARXNG_QUERY_URL = "http://searxng:8080/search?q=<query>";

        # RAG/PDF embeddings → gateway `embeddings` → Lemonade
        # Qwen3-Embedding-0.6B (1024-dim). Renaming the alias is free; MOVING
        # `embeddings` to another model needs a knowledge-base re-index
        # (Admin › Settings › Documents), vectors of two models do not mix.
        RAG_OPENAI_API_BASE_URL = "http://litellm:4000/v1";

        # Vector store: pgvector on the shared cluster (Open WebUI's own
        # tables in the open_webui db — PGVECTOR_DB_URL defaults to
        # DATABASE_URL), replacing the local Chroma file so RAG storage
        # rides the cluster backup. This is Open WebUI's *own* RAG store —
        # unrelated to any vector store behind the gateway (those are
        # for programmatic/API RAG; Open WebUI can't consume them).
        # Pin the column dimension to the embedder's 1024 (default 1536
        # would zero-pad every vector). <2000 → plain `vector`, no halfvec.
        # The extension is pre-created by the app-db bootstrap; Open WebUI
        # also runs CREATE EXTENSION IF NOT EXISTS (PGVECTOR_CREATE_EXTENSION
        # default true) — idempotent.

        # RAG reranker — second-stage precision. Hybrid search retrieves a
        # wider candidate set, then a cross-encoder re-scores query+chunk
        # jointly and keeps the best. OWUI's ExternalReranker POSTs
        # {model,query,documents,top_n} with its virtual key (above) to the
        # URL as given and reads results[].relevance_score — LiteLLM's /rerank
        # shape, served by the synced `reranking` route (Lemonade).
        RAG_EXTERNAL_RERANKER_URL = "http://litellm:4000/v1/rerank";
        RAG_TOP_K_RERANKER = "10"; # fetch 10 candidates, rerank down to TOP_K
        # Chunks fed to the model after reranking. Default 3 is tight for a
        # real knowledge base; `smart` serves a 64k window, so keep more
        # of the reranked winners for better-grounded answers.

        # Image generation → gateway `image` → Lemonade Z-Image-Turbo (GPU).
        # `image` is the fast model: few steps, reliable prompt adherence.
        # `image-hq` (slower, higher quality) is reachable per request.
        IMAGES_OPENAI_API_BASE_URL = "http://litellm:4000/v1";

        # Native OIDC SSO via Pocket ID (docs/features/.../auth/sso). The
        # client id/secret ride env.sops; issuer is the fleet SSO URL.
        # Local password login stays available as break-glass (login form
        # not disabled), matching grafana. New accounts come via SSO
        # only (ENABLE_SIGNUP=false); OAuth logins merge into an existing
        # account with the same email, so the admin account already made
        # keeps its role.
        OAUTH_MERGE_ACCOUNTS_BY_EMAIL = "true";
        # Skip the Open WebUI sign-in page — go straight to Pocket ID.
        # The frontend only auto-redirects when there's a single provider
        # (we have one) AND the login form is disabled — so
        # ENABLE_LOGIN_FORM MUST be false for the redirect to fire.
        # Break-glass local password login is still reachable at
        # /auth?form=true: the `form` query param both suppresses the
        # auto-redirect and force-renders the password fields (the render
        # gate is `enable_login_form || enable_ldap || form-param`).
        OPENID_PROVIDER_URL = "${config.fleet.sso.issuerUrl}/.well-known/openid-configuration";
        OPENID_REDIRECT_URI = "https://${config.fleet.webApps.open-webui.hostname}/oauth/oidc/callback";
        DEFAULT_USER_ROLE = "pending";

        # Programmatic access (daedalus reads the admin API).
        # Note the PLURAL name — `ENABLE_API_KEY` is a different, unrelated
        # setting and silently does nothing here. Upstream default is
        # "False", and the flag gates key creation for EVERY role: the
        # permission check ORs it ahead of the admin bypass, so with it off
        # even an admin gets 403 and the Account → API Keys section is
        # hidden. UI-toggling it would not survive a restart under
        # ENABLE_PERSISTENT_CONFIG=false, so it is declared here.
        ENABLE_API_KEYS = "true";

        # Behind traefik — trust the forwarded proto/host.

        # OpenTelemetry metrics → alloy (the box's collector) over
        # monitoring-net. Open WebUI's exporter is OTLP/gRPC-only and
        # Prometheus's OTLP receiver is HTTP-only, so alloy bridges gRPC→HTTP
        # (see the logging module). Feeds the "AI" Grafana dashboard.

        # Don't phone home.
      };

      # DATABASE_URL from the app-db bootstrap; WEBUI_SECRET_KEY from the
      # first-boot secrets file; OPENAI_API_KEY (+ AUDIO_STT key) rendered
      # from the LiteLLM master key. Later files win on key collisions.
      environmentFiles = [
        config.fleet.appDatabases.open_webui.envFile
        webuiSecretFile
        litellmKeyFile
      ];
    };
  };
}
