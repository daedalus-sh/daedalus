# matrix — a private Matrix homeserver whose only job is to carry bridges:
# Synapse plus mautrix-whatsapp and mautrix-linkedin, for one client, the
# operator's own MCP server (one instance per network). No federation, no
# registration, no client but that one, nothing published: no webApp, no
# Pi-hole name, no tunnel route. Read 2026-10-30 against Synapse v1.164.1 and
# mautrix-whatsapp v26.10 (mautrix-go v0.32), the source and the docs; LinkedIn
# added 2026-11-04, read against mautrix-linkedin at 3127fea.
#
# ── what runs where ────────────────────────────────────────────────────
#
# Five containers in ONE network namespace, owned by `matrix` (catatonit -P,
# nothing else, so no update of the others ever bounces the namespace):
#   matrix-synapse   the homeserver, 127.0.0.1:8008 (client API only)
#   matrix-whatsapp  a bridge, 127.0.0.1:29318 (appservice + provisioning)
#   matrix-linkedin  a bridge, 127.0.0.1:29341 (appservice + provisioning)
#   matrix-status    writes /run/matrix-dashboard/status.json for daedalus's
#                    Communications › Matrix tab, and runs the link CLIs
# All four listen on loopback inside the namespace, so nothing outside it can
# reach them: a loopback listener is unreachable even from the rest of the
# rootless netns (tested 2026-10-30). The namespace sits on `matrix-net`
# (pinned, for the MCP server to join later at a fixed address) and on
# app-db-net, to reach the shared cluster as `pg`.
#
# ── the fence ──────────────────────────────────────────────────────────
#
# A podman bridge isolates nothing here (see hermes-agent's header), so a
# firewall in the namespace, loaded by podman-matrix's ExecStartPost and
# re-checked every minute (the shared engine policy owner):
#   in : loopback and replies only — nothing outside may open a connection
#   out: loopback, replies, DNS to the two bridge gateways, pg:5432 for
#        Synapse and the bridges; then the bridges' uids alone go on, through
#        the shared policy: every private / link-local / CGNAT / multicast range
#        rejected, then the internet (WhatsApp's and LinkedIn's servers and
#        media CDNs); every other uid is REJECTED (Synapse federates with
#        nobody and needs no egress at all)
#   v6 : dropped, and disabled by sysctl
# app-db-net is the engine's and unpinned, so the shared loader reads its subnet and
# gateway when it loads.
#
# ── where each binary comes from ───────────────────────────────────────
#
#   Synapse  Element's image, digest-pinned. Every tag is signed keylessly
#            by element-hq/synapse's docker.yml workflow; the pin below was
#            verified with `cosign verify --certificate-identity
#            https://github.com/element-hq/synapse/.github/workflows/docker.yml@refs/tags/<tag>
#            --certificate-oidc-issuer https://token.actions.githubusercontent.com`
#            before it was written. This box does not check signatures itself
#            (policy.json accepts anything): re-run that on every bump. Run
#            as uid 2014 with its own python entry, bypassing start.py (which
#            starts as root to gosu).
#   bridge   nixpkgs' mautrix-whatsapp (tagged source, Hydra), built with
#            goolm: end-to-bridge encryption is off, so no crypto runs, and
#            libolm (knownVulnerabilities) needs no box-wide permit. The
#            official image is unsigned and its CI runs a Beeper deploy tool;
#            not used. No ffmpeg in the image: converting Matrix-side GIFs,
#            videos and voice notes for WhatsApp fails (nothing sends media yet)
#            and incoming media is never transcoded on this box.
#   linkedin mautrix-linkedin, built here (./mautrix-linkedin.nix) from a pinned
#            commit on main: nixpkgs has no release, and the tagged v0.2609.0
#            sends a hard-coded Chrome 141 that LinkedIn reads as a stolen
#            session (~20 s of bridge per login, reported upstream); main keeps
#            the browser's own headers (#70) and adds a native password login.
#            Same goolm build as WhatsApp's, no libolm. Moved by hand: read
#            the commits since the pin first.
#   status   the host's (statusPackage): stdlib-only Go, built on the box.
#
# ── data ───────────────────────────────────────────────────────────────
#
# All three databases are on the shared cluster (fleet.appDatabases), `private`:
# the read-only claude_ro role gets no CONNECT on them. matrix_synapse holds
# every bridged message in PLAINTEXT (portals are unencrypted on purpose:
# the bridge holds the plaintext anyway, and the MCP server needs no Megolm);
# matrix_whatsapp holds whatsmeow's device keys — a copy of it IS the linked
# device until the phone unlinks it. matrix_linkedin holds the LinkedIn
# session (its cookies): a copy of it is a signed-in LinkedIn. Synapse wants C collation
# (`collation = "C"`). The media store and the signing key are under
# <stateRoot>/matrix/synapse. All of it is snapshotted and mirrored.
#
# Secrets are machine-made: matrix-secrets.service mints them once into
# <machineState>/matrix/secrets.env (root 0600) and renders, at every start,
# each consumer's files under /run/matrix-stack/secrets. Rotate one by deleting its line
# and restarting the stack (the appservice tokens and the provisioning
# secret rotate freely; a changed OPERATOR_PASSWORD locks matrix-status out
# of the existing account).
#
# ── accounts ───────────────────────────────────────────────────────────
#
# @<operator>:<baseDomain> is created by matrix-status through Synapse's
# shared-secret registration, NOT an admin, with a minted password. It is
# the Matrix user logged into the bridges, i.e. the one whose messages go out
# as the WhatsApp and LinkedIn accounts.  is the MCP servers' account:
# in every chat the operator is in (matrix-status invites it with the owning
# bridge's own echo marker, so no bridge carries the invite to the network),
# never permitted on a bridge. `server_name` is the base domain and can never
# change: it is in every user and room ID.
#
# Double puppeting: a second registration whose namespace is the operator's
# MXID alone (not `@.*`), so the bridge joins portals as the operator and the
# phone's own messages arrive as the operator, without a token that could act
# as anyone else.
#
# ── linking WhatsApp ───────────────────────────────────────────────────
#
#   matrix-whatsapp-link qr               QR in the terminal; on the phone:
#                                         Linked devices › Link a device
#   matrix-whatsapp-link phone +<number>  an 8-character code; on the phone:
#                                         Link with phone number instead
#   matrix-whatsapp-link logout           unlink
# A QR rotates every 20 s, six of them, then the attempt times out. An
# account with a passkey may be asked for it after the scan, which only
# web.whatsapp.com can answer: the CLI says so and cancels. The phone must
# come online every ~14 days or WhatsApp drops linked devices (the bridge
# warns at 12; the status file carries it).
#
# ── linking LinkedIn ───────────────────────────────────────────────────
#
#   matrix-linkedin-link password  email or phone, password (no echo), then
#                                  the code LinkedIn sends, or approval in its
#                                  app; the bridge signs in itself
#   matrix-linkedin-link cookies   paste one request copied from Chrome
#                                  (DevTools › Network › Copy as cURL (bash)),
#                                  signed in; the bridge keeps that session
#   matrix-linkedin-link logout
# On a terminal on the box: what is typed goes to the bridge on the
# namespace's loopback and is not stored by the command. LinkedIn's terms
# forbid this kind of client (User Agreement §8.2, accepted by the operator
# 2026-11-04), and it ends sessions at will: the status file shows a login
# gone bad, and the fix is linking again.
#
# ── settings that matter (see the bridge's source) ─────────────────────
#
# - logging at info: at debug the bridge logs every Matrix request body, i.e.
#   every message, which would ship to Loki.
# - command_prefix: a Matrix message starting with it, in ANY room, is a
#   bridge command (`logout`, `delete-chat`); the MCP server must refuse to
#   send such text.
# - status_endpoint / message_send_checkpoint_endpoint stay null: they POST
#   the appservice token to whatever they name.
# - Status broadcast off (contacts' Status posts stay off Matrix), URL
#   previews off, the 7-day plaintext retry store off, analytics off, relay
#   off, permissions: the operator alone.
# - history: WhatsApp's default (about three months) at pairing, not a year.
# - LinkedIn: rooms for the 50 most recently active conversations (default
#   10), every conversation checked for news; command prefix `!li`.

#
# The host brings:
#   fleet.modules.matrix.enable          the switch (default off, as every catalog module)
#   fleet.modules.matrix.whatsapp        version, rev, hash, vendorHash of the mautrix-whatsapp release
#   fleet.modules.matrix.linkedin        version, hash, vendorHash of the mautrix-linkedin release
#   fleet.modules.matrix.statusPackage   the status program (mainProgram `matrix-status`)
#   fleet.modules.matrix.reader.package  the MCP servers' program (matrix-bridge-mcp)
#   fleet.manualPins                     the Updates rows of those four (containers
#                                        matrix-whatsapp, matrix-linkedin, matrix-status,
#                                        matrix-mcp + matrix-mcp-linkedin), beside the
#                                        values; `fleet.modules.matrix.tags` gives the
#                                        bridges' versions as their releases are tagged
#   fleet.modules.app-db                 on: the three databases live on the shared cluster
#   site/network.json                    the bridges `matrix` and `matrix-mcp` (each a /24)
#                                        and the peer `matrix-mcp.litellm`
{
  appFolder,
  config,
  lib,
  pkgs,
  enginePath,
  hostUid,
  mkRootlessContainer,
  mkSecretRender,
  ...
}:

let
  cfg = config.fleet.modules.matrix;
  serverName = config.fleet.baseDomain;
  operator = config.fleet.operator.user;
  operatorMxid = "@${operator}:${serverName}";
  # The MCP server's account (see the header): in every chat, sends nothing.
  reader = "reader";
  escapedServer = lib.escapeRegex serverName;

  synapseImage =
    config.fleet.images.${config.fleet.moduleDefinitions.matrix.components.matrix-synapse.pin};

  # nixpkgs' recipe (goolm) on the release the host pins (`whatsapp`), which
  # may be newer than the one nixpkgs packages.
  bridgePkg = (pkgs.mautrix-whatsapp.override { withGoolm = true; }).overrideAttrs (_: {
    inherit (cfg.whatsapp) version;
    src = pkgs.fetchFromGitHub {
      owner = "mautrix";
      repo = "whatsapp";
      inherit (cfg.whatsapp) rev hash;
    };
    inherit (cfg.whatsapp) vendorHash;
  });
  # The recipe says 26.11; the bridge tags it v0.2611.0. The tag shape is what
  # its releases are listed by, so that is the version both rows report.
  bridgeTag =
    let
      v = lib.splitString "." bridgePkg.version;
    in
    "0.${lib.elemAt v 0}${lib.elemAt v 1}.${if lib.length v > 2 then lib.elemAt v 2 else "0"}";

  # Built here from the release tag the host pins (see the file): nixpkgs has
  # no package.
  linkedinPkg = pkgs.callPackage ./mautrix-linkedin.nix {
    inherit (cfg.linkedin) version hash vendorHash;
  };
  linkedinTag = linkedinPkg.version;

  # The status program (the host's: its source, its build and its `local`
  # Updates row live in the configuration).
  statusPkg = cfg.statusPackage;
  # The MCP servers' program (the host's: its own repo, a flake input there).
  matrixBridgeMcp = cfg.reader.package;

  # Container uids, each its own host uid (99999 + n); the fence names them.
  uids = {
    bridge = 2011; # mautrix-whatsapp
    status = 2012;
    linkedin = 2013; # mautrix-linkedin
    synapse = 2014;
  };

  # Where the bearer litellm presents is rendered (mkSecretRender).
  mcpTokenDir = "/run/matrix-mcp-litellm";

  # The MCP servers: one instance per network, each in its own namespace on
  # one bridge, which litellm joins at a fixed address (the only one their
  # fences admit). Same image and the same reader account; each instance sees
  # its own network's chats only (MATRIX_NETWORK), signs in as its own device,
  # and takes its own bearer, so a key granted one network opens nothing else.
  mcp = {
    uid = 2015;
    port = 8080;
    network = "matrix-mcp";
    subnet = config.fleet.allocations.subnets."matrix-mcp";
    litellmIp = config.fleet.allocations.peer "matrix-mcp" "litellm";
    # litellm's own port, dialled back by IP for transcribe: the fence leaves
    # the namespace no DNS.
    litellmPort = 4000;
  };
  mcpInstances = {
    # The WhatsApp instance keeps the name, device and token it was born with.
    matrix-mcp = {
      network = "whatsapp";
      name = "WhatsApp";
      device = "MCPSERVER";
      envFile = "mcp.env";
      tokenVar = "MCP_TOKEN";
      litellmEnv = "MATRIX_MCP_TOKEN";
    };
    matrix-mcp-linkedin = {
      network = "linkedin";
      name = "LinkedIn";
      device = "MCPLINKEDIN";
      envFile = "mcp-linkedin.env";
      tokenVar = "LI_MCP_TOKEN";
      litellmEnv = "MATRIX_MCP_LINKEDIN_TOKEN";
    };
  };

  network = "matrix";
  subnet = config.fleet.allocations.subnets."matrix";
  gateway = config.fleet.allocations.gateway24 network;

  synapsePort = 8008;
  bridgePort = 29318;
  linkedinPort = 29341; # the bridge's own default

  synapseDir = appFolder "matrix" "synapse";
  secretsDir = "${config.fleet.machineState}/matrix";
  # Not /run/matrix (podman-matrix's own RuntimeDirectory); a `/secrets/` path
  # so the operator's session guard fences reads of it like /run/secrets.
  runDir = "/run/matrix-stack/secrets";
  statusDir = "/run/matrix-dashboard"; # not /run/matrix-status: that unit's RuntimeDirectory
  # Synapse's client API as a unix socket, for the MCP server alone (only it
  # mounts this directory): no TCP into the namespace at all.
  socketDir = "/run/matrix-stack/socket";

  containers = [
    "matrix-synapse"
    "matrix-whatsapp"
    "matrix-linkedin"
    "matrix-status"
  ]
  ++ lib.attrNames mcpInstances;
  units = map (c: "podman-${c}.service") containers;

  json = pkgs.formats.json { };

  # ── Synapse ─────────────────────────────────────────────────────────
  # JSON is YAML. Secrets and the database block live in the rendered
  # /secrets/secrets.yaml, a second --config-path: Synapse merges config
  # files at the top level only, so `database` is whole there.
  synapseConfig = json.generate "homeserver.yaml" {
    server_name = serverName;
    public_baseurl = "http://127.0.0.1:${toString synapsePort}/";
    pid_file = "/tmp/homeserver.pid";
    listeners = [
      {
        port = synapsePort;
        bind_addresses = [ "127.0.0.1" ];
        type = "http";
        tls = false;
        x_forwarded = false;
        resources = [
          {
            names = [ "client" ];
            compress = false;
          }
        ];
      }
      {
        path = "/socket/client.sock";
        mode = 438; # 0666: the directory is the gate, and only the MCP mounts it
        type = "http";
        # A unix socket has no client address; Synapse then takes it from
        # X-Forwarded-For (a login without one is a 500). The MCP sends it,
        # and nothing else reaches this socket.
        x_forwarded = true;
        resources = [
          {
            names = [ "client" ];
            compress = false;
          }
        ];
      }
    ];
    # Two local users and no federation: the defaults are sized for strangers.
    # The reader joins every chat the operator is in, hundreds at a fresh link.
    rc_invites = {
      per_room = {
        per_second = 10;
        burst_count = 100;
      };
      per_user = {
        per_second = 10;
        burst_count = 100;
      };
      per_issuer = {
        per_second = 10;
        burst_count = 100;
      };
    };
    rc_joins.local = {
      per_second = 10;
      burst_count = 100;
    };
    # The invites are state events (they carry the bridge's echo marker), and
    # Synapse meters those as messages. The bridge, an appservice, is exempt.
    rc_message = {
      per_second = 10;
      burst_count = 100;
    };
    log_config = "/config/log.yaml";
    signing_key_path = "/data/signing.key";
    media_store_path = "/data/media_store";
    report_stats = false;
    enable_metrics = false;
    # Federation off: the documented way, plus no key servers to ask.
    federation_domain_whitelist = [ ];
    trusted_key_servers = [ ];
    suppress_key_server_warning = true;
    allow_public_rooms_over_federation = false;
    enable_registration = false;
    url_preview_enabled = false;
    presence.enabled = false;
    push.include_content = false;
    max_upload_size = "100M";
    require_auth_for_profile_requests = true;
    limit_profile_requests_to_users_who_share_rooms = true;
    app_service_config_files = [
      "/secrets/whatsapp-registration.yaml"
      "/secrets/linkedin-registration.yaml"
      "/secrets/doublepuppet-registration.yaml"
    ];
  };

  synapseLog = json.generate "log.yaml" {
    version = 1;
    formatters.precise.format = "%(asctime)s - %(name)s - %(lineno)d - %(levelname)s - %(request)s - %(message)s";
    handlers.console = {
      class = "logging.StreamHandler";
      formatter = "precise";
    };
    loggers = {
      # Every request line names a room; info is enough for the rest.
      "synapse.access.http".level = "WARNING";
      "synapse.http.server".level = "WARNING";
      "synapse.storage.SQL".level = "INFO";
    };
    root = {
      level = "INFO";
      handlers = [ "console" ];
    };
    disable_existing_loggers = false;
  };

  # The registrations' secret fields (as_token, hs_token, sender_localpart)
  # are filled in by matrix-secrets.
  # A bridge's registration: its bot `@<id>bot` and its ghosts `@<id>_…`.
  # matrix-status knows a room's bridge by that same prefix.
  mkRegistration =
    id: port:
    json.generate "${id}-registration.yaml" {
      inherit id;
      url = "http://127.0.0.1:${toString port}";
      rate_limited = false;
      receive_ephemeral = true;
      "de.sorunome.msc2409.push_ephemeral" = true;
      namespaces = {
        users = [
          {
            regex = "^@${id}bot:${escapedServer}$";
            exclusive = true;
          }
          {
            regex = "^@${id}_.*:${escapedServer}$";
            exclusive = true;
          }
        ];
        aliases = [ ];
        rooms = [ ];
      };
    };
  whatsappRegistration = mkRegistration "whatsapp" bridgePort;
  linkedinRegistration = mkRegistration "linkedin" linkedinPort;

  doublePuppetRegistration = json.generate "doublepuppet-registration.yaml" {
    id = "doublepuppet";
    url = null;
    rate_limited = false;
    namespaces = {
      users = [
        {
          regex = "^${lib.escapeRegex operatorMxid}$";
          exclusive = false;
        }
      ];
      aliases = [ ];
      rooms = [ ];
    };
  };

  # ── the bridge ──────────────────────────────────────────────────────
  # Partial on purpose: run with -n, the bridge merges it over its own
  # example config in memory (configupgrade.DoBytes) and writes nothing. The
  # secrets (tokens, database URI, provisioning secret, pickle key, double
  # puppet secret) are filled in by matrix-secrets. Every bridgev2 bridge
  # takes the same shape; only `network` is its own.
  mkBridgeConfig =
    {
      id,
      port,
      prefix,
      botName,
      network,
    }:
    json.generate "mautrix-${id}.json" {
      inherit network;
      bridge = {
        command_prefix = prefix;
        personal_filtering_spaces = true;
        bridge_matrix_leave = false;
        bridge_status_notices = "errors";
        cleanup_on_logout.enabled = false;
        relay.enabled = false;
        # The default kicks every non-ghost Matrix user without a login out of a
        # portal at a full member sync: the reader, from every chat.
        kick_matrix_users = false;
        permissions = {
          "*" = "block";
          ${operatorMxid} = "admin";
        };
      };
      database = {
        type = "postgres";
        max_open_conns = 5;
        max_idle_conns = 1;
      };
      homeserver = {
        address = "http://127.0.0.1:${toString synapsePort}";
        domain = serverName;
        software = "standard";
        status_endpoint = null;
        message_send_checkpoint_endpoint = null;
        async_media = false;
        websocket = false;
      };
      appservice = {
        address = "http://127.0.0.1:${toString port}";
        hostname = "127.0.0.1";
        inherit port id;
        bot = {
          username = "${id}bot";
          displayname = botName;
        };
        ephemeral_events = true;
        async_transactions = false;
        username_template = "${id}_{{.}}";
      };
      matrix = {
        message_status_events = true;
        delivery_receipts = false;
        message_error_notices = true;
        federate_rooms = false;
      };
      analytics.token = null;
      provisioning = {
        allow_matrix_auth = false;
        debug_endpoints = false;
        enable_session_transfers = false;
      };
      public_media.enabled = false;
      direct_media.enabled = false;
      backfill = {
        enabled = true;
        max_initial_messages = 50;
        max_catchup_messages = 500;
        queue.enabled = false;
      };
      double_puppet = {
        servers = { };
        allow_discovery = false;
      };
      encryption = {
        allow = false;
        default = false;
        require = false;
        appservice = false;
      };
      logging = {
        min_level = "info";
        writers = [
          {
            type = "stdout";
            format = "json";
          }
        ];
      };
    };

  bridgeConfig = mkBridgeConfig {
    id = "whatsapp";
    port = bridgePort;
    prefix = "!wa";
    botName = "WhatsApp bridge bot";
    network = {
      # What the phone's Linked devices list shows, sent once at QR pairing
      # (re-link to change it; a pairing-code login hard-codes "Chrome (Linux)").
      # `desktop` (the WhatsApp Desktop platform) draws a computer and shows
      # os_name; "unknown" draws "?" and hides the name behind "Other device".
      # The name stays off "Matrix" and "bridge": WhatsApp sees it.
      os_name = "Daedalus";
      browser_name = "desktop";
      enable_status_broadcast = false;
      disable_status_broadcast_send = true;
      send_presence_on_typing = false;
      url_previews = false;
      use_whatsapp_retry_store = false;
      extev_polls = false;
      history_sync = {
        request_full_sync = false;
        max_initial_conversations = -1;
      };
    };
  };

  linkedinConfig = mkBridgeConfig {
    id = "linkedin";
    port = linkedinPort;
    prefix = "!li";
    botName = "LinkedIn bridge bot";
    network = {
      # The bridge's own default, spelled out: names carry "(LinkedIn)".
      displayname_template = "{{ with .Organization }}{{ . }}{{ else }}{{ .FirstName }} {{ .LastName }}{{ end }} (LinkedIn)";
      # Debug-level dumps of login answers; off, and the logs stay at info.
      log_redacted_login_responses = false;
      sync = {
        # Check every conversation for news, but make rooms for the 50 most
        # recent only (the default is 10): enough to read from Claude, and a
        # first sync that asks LinkedIn for less than the whole inbox. An
        # older conversation gets its room when it moves.
        update_limit = 0;
        create_limit = 50;
      };
    };
  };

  # ── images (nix-built; Synapse's is upstream) ───────────────────────
  passwd =
    name: uid:
    pkgs.runCommand "${name}-passwd" { } ''
      mkdir -p $out/etc
      echo '${name}:x:${toString uid}:${toString uid}::/tmp:/sbin/nologin' > $out/etc/passwd
      echo '${name}:x:${toString uid}:' > $out/etc/group
    '';

  mkBridgeImage =
    {
      name,
      pkg,
      uid,
    }:
    pkgs.dockerTools.streamLayeredImage {
      name = "localhost/${name}";
      contents = [
        pkgs.cacert
        (passwd "bridge" uid)
      ];
      extraCommands = "mkdir -p -m 1777 tmp";
      config = {
        # Synapse first: the bridge exits when the homeserver does not answer.
        Entrypoint = [
          (lib.getExe statusPkg)
          "wait"
          "http://127.0.0.1:${toString synapsePort}/health"
          "--"
          (lib.getExe pkg)
          "-c"
          "/config/config.yaml"
          "-n"
        ];
        User = "${toString uid}:${toString uid}";
        WorkingDir = "/tmp";
        Env = [ "SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt" ];
      };
    };
  bridgeImage = mkBridgeImage {
    name = "mautrix-whatsapp";
    pkg = bridgePkg;
    uid = uids.bridge;
  };
  linkedinImage = mkBridgeImage {
    name = "mautrix-linkedin";
    pkg = linkedinPkg;
    uid = uids.linkedin;
  };

  statusImage = pkgs.dockerTools.streamLayeredImage {
    name = "localhost/matrix-status";
    contents = [ (passwd "status" uids.status) ];
    config = {
      Entrypoint = [ (lib.getExe statusPkg) ];
      Cmd = [ "run" ];
      User = "${toString uids.status}:${toString uids.status}";
      Env = [
        "SYNAPSE_URL=http://127.0.0.1:${toString synapsePort}"
        "WHATSAPP_URL=http://127.0.0.1:${toString bridgePort}"
        "LINKEDIN_URL=http://127.0.0.1:${toString linkedinPort}"
        "SERVER_NAME=${serverName}"
        "OPERATOR_LOCALPART=${operator}"
        "READER_LOCALPART=${reader}"
        "STATUS_FILE=/status/status.json"
      ];
    };
  };

  # One image for every MCP instance; what an instance serves is its
  # container's environment (mcpInstances).
  mcpImage = pkgs.dockerTools.streamLayeredImage {
    name = "localhost/matrix-bridge-mcp";
    contents = [ (passwd "mcp" mcp.uid) ];
    config = {
      Entrypoint = [ (lib.getExe matrixBridgeMcp) ];
      User = "${toString mcp.uid}:${toString mcp.uid}";
      Env = [
        "MATRIX_SOCKET=/socket/client.sock"
        "MATRIX_USER=${reader}"
        "MATRIX_OPERATOR=${operatorMxid}"
        "MCP_LISTEN=0.0.0.0:${toString mcp.port}"
      ];
    };
  };

  imageOf = s: "${s.imageName}:${s.imageTag}";

  hardening = [
    "--cap-drop=ALL"
    "--read-only"
    "--init"
  ];

  # ── secrets ─────────────────────────────────────────────────────────
  secrets = pkgs.writeShellApplication {
    name = "matrix-secrets";
    runtimeInputs = [
      pkgs.openssl
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.jq
    ];
    text = ''
      SECRETS_DIR=${lib.escapeShellArg secretsDir}
      RUN_DIR=${runDir}
      SYNAPSE_DB_ENV=${lib.escapeShellArg config.fleet.appDatabases.matrix_synapse.envFile}
      BRIDGE_DB_ENV=${lib.escapeShellArg config.fleet.appDatabases.matrix_whatsapp.envFile}
      LINKEDIN_DB_ENV=${lib.escapeShellArg config.fleet.appDatabases.matrix_linkedin.envFile}
      DB_HOST=${config.fleet.appDatabases.matrix_synapse.dbHost}
      DB_PORT=${toString config.fleet.appDatabases.matrix_synapse.dbPort}
      SERVER_NAME=${lib.escapeShellArg serverName}
      WHATSAPP_REGISTRATION=${whatsappRegistration}
      LINKEDIN_REGISTRATION=${linkedinRegistration}
      DOUBLEPUPPET_REGISTRATION=${doublePuppetRegistration}
      BRIDGE_CONFIG=${bridgeConfig}
      LINKEDIN_CONFIG=${linkedinConfig}
      SYNAPSE_OWNER=${toString (hostUid uids.synapse)}
      BRIDGE_OWNER=${toString (hostUid uids.bridge)}
      LINKEDIN_OWNER=${toString (hostUid uids.linkedin)}
      OPERATOR_USER=${lib.escapeShellArg config.fleet.appsUser.user}
      OPERATOR_GROUP=${lib.escapeShellArg config.fleet.appsUser.group}

      ${builtins.readFile ./assets/secrets.sh}
    '';
  };

  # ── the fence ───────────────────────────────────────────────────────
  # All three namespaces have an idle owner. Consumers start only after
  # the owner has installed and verified its complete policy.
  inherit (import (enginePath + "/platform/lib/fence.nix") { inherit pkgs; }) mkOwner;
  bridgeUids = [
    uids.bridge
    uids.linkedin
  ];
  dbAddress = field: {
    bridge = "app-db-net";
    inherit field;
  };
  dns =
    lib.concatMap
      (
        address:
        map
          (proto: {
            inherit address proto;
            port = 53;
          })
          [
            "udp"
            "tcp"
          ]
      )
      [
        gateway
        (dbAddress "gateway")
      ];
  matrixFence = mkOwner {
    name = "matrix";
    tenants = config.fleet.networkGroups.matrix.tenants;
    policy.members =
      map
        (uid: {
          inherit uid;
          peers =
            dns
            ++ lib.optional (uid != uids.status) {
              address = dbAddress "subnet";
              port = 5432;
            };
          internet = builtins.elem uid bridgeUids;
        })
        (
          [
            uids.synapse
            uids.status
          ]
          ++ bridgeUids
        );
  };
  ownerOf = c: "${c}-netns";
  owners = map ownerOf (lib.attrNames mcpInstances);
  fences = {
    matrix = matrixFence;
  }
  // lib.mapAttrs (
    c: _:
    mkOwner {
      name = ownerOf c;
      tenants = [ c ];
      policy = {
        inbound = [
          {
            address = mcp.litellmIp;
            inherit (mcp) port;
          }
        ];
        members = [
          {
            inherit (mcp) uid;
            peers = [
              {
                address = mcp.litellmIp;
                port = mcp.litellmPort;
              }
            ];
          }
        ];
      };
    }
  ) mcpInstances;
  ownerContainer =
    f:
    mkRootlessContainer (
      f.container
      // {
        namespaceKind = "pod";
        extraOptions = f.container.extraOptions ++ [
          "--sysctl=net.ipv6.conf.all.disable_ipv6=1"
          "--memory=32m"
          "--pids-limit=16"
        ];
      }
    );
  fenceConfig = {
    virtualisation.oci-containers.containers = lib.mapAttrs' (
      c: _: lib.nameValuePair (ownerOf c) (ownerContainer fences.${c})
    ) mcpInstances;
    systemd.services = lib.mkMerge (
      lib.mapAttrsToList (
        c: f:
        let
          owner = if c == "matrix" then c else ownerOf c;
          unit = "podman-${owner}.service";
          check = pkgs.writeShellApplication {
            name = "${c}-fence-check";
            runtimeInputs = [ config.systemd.package ];
            text = ''
              if systemctl is-active --quiet ${unit}; then
                exec ${lib.getExe f.load}
              fi
            '';
          };
          members =
            if c == "matrix" then
              [
                "matrix-whatsapp"
                "matrix-linkedin"
                "matrix-status"
                "matrix-synapse"
              ]
            else
              [ c ];
        in
        (lib.genAttrs (map (m: "podman-${m}") members) (_: f.tenantService))
        // {
          "podman-${owner}" = f.ownerService;
          "${c}-fence-check" = {
            description = "Re-check the ${c} network fence";
            after = [
              "podman-rootless-ready.service"
              "linger-users.service"
              unit
            ];
            path = [ "/run/wrappers" ];
            serviceConfig = {
              Type = "oneshot";
              User = config.fleet.appsUser.user;
              Group = config.fleet.appsUser.group;
              Environment = "XDG_RUNTIME_DIR=${config.fleet.appsUser.runtimeDir}";
              ExecStart = lib.getExe check;
            };
          };
        }
      ) fences
    );
    systemd.timers = lib.mapAttrs' (
      c: _:
      lib.nameValuePair "${c}-fence-check" {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnBootSec = "3min";
          OnUnitActiveSec = "1min";
          AccuracySec = "5s";
        };
      }
    ) fences;
    fleet.monitoredJobs = lib.mapAttrs' (c: _: lib.nameValuePair "${c}-fence-check" { }) fences;
  };

  link = pkgs.writeShellApplication {
    name = "matrix-whatsapp-link";
    runtimeInputs = [
      pkgs.podman
      pkgs.util-linux # runuser
      pkgs.qrencode
      pkgs.coreutils
    ];
    text = ''
      OPERATOR=${lib.escapeShellArg config.fleet.appsUser.user}
      RUNTIME_DIR=${lib.escapeShellArg config.fleet.appsUser.runtimeDir}
      CONTAINER=matrix-status
      STATUS_BIN=${lib.getExe statusPkg}

      ${builtins.readFile ./assets/link.sh}
    '';
  };

  linkedinLink = pkgs.writeShellApplication {
    name = "matrix-linkedin-link";
    runtimeInputs = [
      pkgs.podman
      pkgs.util-linux # runuser
      pkgs.coreutils
    ];
    text = ''
      OPERATOR=${lib.escapeShellArg config.fleet.appsUser.user}
      RUNTIME_DIR=${lib.escapeShellArg config.fleet.appsUser.runtimeDir}
      CONTAINER=matrix-status
      STATUS_BIN=${lib.getExe statusPkg}

      ${builtins.readFile ./assets/linkedin-link.sh}
    '';
  };
in
{
  options.fleet.modules.matrix = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "A private, unfederated Matrix homeserver carrying the mautrix WhatsApp and LinkedIn bridges, for the operator's own MCP servers.";
    };

    whatsapp = {
      version = lib.mkOption {
        type = lib.types.str;
        example = "26.11";
        description = "mautrix-whatsapp's version as nixpkgs' recipe spells it (the bridge tags it v0.YYMM.patch).";
      };
      rev = lib.mkOption {
        type = lib.types.str;
        example = "v0.2611.0";
        description = "The release tag the bridge is built from.";
      };
      hash = lib.mkOption {
        type = lib.types.str;
        example = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        description = "SRI hash of that tag's source tree.";
      };
      vendorHash = lib.mkOption {
        type = lib.types.str;
        example = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        description = "SRI hash of its Go modules.";
      };
    };

    linkedin = {
      version = lib.mkOption {
        type = lib.types.str;
        example = "0.2611.0";
        description = "The mautrix-linkedin release (tag without its `v`) built by ./mautrix-linkedin.nix.";
      };
      hash = lib.mkOption {
        type = lib.types.str;
        example = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        description = "SRI hash of that tag's source tree.";
      };
      vendorHash = lib.mkOption {
        type = lib.types.str;
        example = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        description = "SRI hash of its Go modules.";
      };
    };

    statusPackage = lib.mkOption {
      type = lib.types.package;
      description = ''
        The status program: writes the Communications › Matrix status file,
        waits for Synapse before each bridge starts, creates the two accounts
        and runs the link CLIs. Its `mainProgram` takes the subcommands
        `run`, `wait` and the link verbs. The host builds it and keeps its
        Updates row (a `local` pin, defined in the configuration).
      '';
    };

    reader.package = lib.mkOption {
      type = lib.types.package;
      description = ''
        The MCP servers' program (one instance per network, as @reader). Its
        Updates row is the host's, beside the input it comes from.
      '';
    };

    tags = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      readOnly = true;
      internal = true;
      description = "The two bridges' versions as their releases are tagged (whatsapp, linkedin), for the host's Updates rows.";
    };
  };

  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      fenceConfig
      {
        assertions = [
          {
            assertion = config.fleet.modules.app-db.enable;
            message = "matrix keeps Synapse's and the bridges' databases on the shared cluster: enable app-db.";
          }
        ];

        fleet.modules.matrix.tags = {
          whatsapp = bridgeTag;
          linkedin = linkedinTag;
        };
        # The Updates rows of what the host pins (the two bridges' releases,
        # the status program, the MCP servers' program) are the host's,
        # beside the values they name: their files are where a bump is made.

        fleet.appDatabases = {
          matrix_synapse = {
            private = true;
            collation = "C";
            consumers = [ "matrix-synapse" ];
          };
          matrix_whatsapp = {
            private = true;
            consumers = [ "matrix-whatsapp" ];
          };
          matrix_linkedin = {
            private = true;
            consumers = [ "matrix-linkedin" ];
          };
        };

        fleet.bridgeSubnets.${network} = subnet;
        fleet.networkRuns = {
          matrix.attachments = [
            network
            "app-db"
          ];
          # The namespace's tenants: `[ ]` pairs with --network=container:matrix.
          matrix-synapse.attachments = [ ];
          matrix-whatsapp.attachments = [ ];
          matrix-linkedin.attachments = [ ];
          matrix-status.attachments = [ ];
        }
        // lib.mapAttrs (_: _: { attachments = [ ]; }) mcpInstances
        // lib.mapAttrs' (
          c: _: lib.nameValuePair (ownerOf c) { attachments = [ "${mcp.network}:alias=${c}" ]; }
        ) mcpInstances;
        fleet.logStacks.matrix = [ "matrix" ] ++ containers ++ owners;
        # The bridges carry private chats: the log viewer never lists them.
        fleet.daedalus.viewer.privatePrefixes = [ "matrix" ];
        fleet.daedalus.metricInputs."communications.matrix.metrics" = "MATRIX_METRICS";
        fleet.manualPins.matrix-netns = {
          version = pkgs.catatonit.version;
          upstream = "openSUSE/catatonit";
          containers = [ "matrix" ] ++ owners;
          note = "Idle namespace owners, updated with the nixpkgs pin.";
        };
        # matrix-status asks each bridge for its state every 30 s; each ask is an
        # info "Access" line naming nothing worth keeping.
        fleet.logDrops = lib.listToAttrs (
          map
            (c: {
              name = "${c}-whoami";
              value = {
                selector = "{container=\"${c}\"}";
                expression = "/_matrix/provision/v3/whoami";
                reason = "matrix_status_poll";
              };
            })
            [
              "matrix-whatsapp"
              "matrix-linkedin"
            ]
        );

        fleet.statePaths = {
          ${dirOf synapseDir} = {
            uid = 0;
            mode = "0755";
          };
          ${synapseDir} = {
            uid = uids.synapse;
            mode = "0700";
          };
          # Names the linked phone, so only the operator's group reads it (the
          # control plane's container runs as the operator): setgid, the status
          # program writes 0640. Never a secret.
          # Synapse makes its socket here; 0755 so the MCP server's uid reaches it.
          ${socketDir} = {
            uid = uids.synapse;
            mode = "0755";
          };
          ${statusDir} = {
            uid = uids.status;
            gid = 0;
            mode = "2750";
          };
        };

        fleet.dashboard.matrix.env = {
          MATRIX_STATUS_FILE = "${statusDir}/status.json";
          MAUTRIX_WHATSAPP_VERSION = bridgeTag;
          MAUTRIX_LINKEDIN_VERSION = linkedinTag;
        };

        systemd.services.matrix-secrets = {
          description = "Mint the Matrix stack's secrets and render each consumer's files";
          before = units;
          wantedBy = units;
          partOf = units;
          after = [
            "local-fs.target"
            "app-db-matrix_synapse-bootstrap.service"
            "app-db-matrix_whatsapp-bootstrap.service"
            "app-db-matrix_linkedin-bootstrap.service"
          ];
          requires = [
            "app-db-matrix_synapse-bootstrap.service"
            "app-db-matrix_whatsapp-bootstrap.service"
            "app-db-matrix_linkedin-bootstrap.service"
          ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            ExecStart = lib.getExe secrets;
            Restart = "on-failure";
            RestartSec = "5s";
          };
        };

        virtualisation.oci-containers.containers = {
          matrix = ownerContainer matrixFence;

          matrix-synapse = mkRootlessContainer {
            image = synapseImage;
            user = "${toString uids.synapse}:${toString uids.synapse}";
            entrypoint = "python";
            cmd = [
              "-m"
              "synapse.app.homeserver"
              "--config-path"
              "/config/homeserver.yaml"
              "--config-path"
              "/secrets/secrets.yaml"
            ];
            environment.HOME = "/tmp";
            volumes = [
              "${synapseDir}:/data"
              "${runDir}/synapse:/secrets:ro"
              "${socketDir}:/socket"
              "${synapseConfig}:/config/homeserver.yaml:ro"
              "${synapseLog}:/config/log.yaml:ro"
            ];
            join = "matrix";
            beforeJoin = hardening;
            extraOptions = [
              "--memory=1g"
              "--memory-swap=1g"
              "--pids-limit=256"
              "--stop-timeout=30"
            ];
          };

          matrix-whatsapp = mkRootlessContainer {
            image = imageOf bridgeImage;
            imageStream = bridgeImage;
            user = "${toString uids.bridge}:${toString uids.bridge}";
            volumes = [ "${runDir}/whatsapp:/config:ro" ];
            dependsOn = [ "matrix-synapse" ];
            join = "matrix";
            beforeJoin = hardening;
            extraOptions = [
              "--memory=512m"
              "--memory-swap=512m"
              "--pids-limit=256"
            ];
          };

          matrix-linkedin = mkRootlessContainer {
            image = imageOf linkedinImage;
            imageStream = linkedinImage;
            user = "${toString uids.linkedin}:${toString uids.linkedin}";
            volumes = [ "${runDir}/linkedin:/config:ro" ];
            dependsOn = [ "matrix-synapse" ];
            join = "matrix";
            beforeJoin = hardening;
            extraOptions = [
              "--memory=512m"
              "--memory-swap=512m"
              "--pids-limit=256"
            ];
          };

          matrix-status = mkRootlessContainer {
            image = imageOf statusImage;
            imageStream = statusImage;
            user = "${toString uids.status}:${toString uids.status}";
            environmentFiles = [ "${runDir}/status.env" ];
            volumes = [ "${statusDir}:/status" ];
            join = "matrix";
            beforeJoin = hardening;
            extraOptions = [
              "--memory=64m"
              "--pids-limit=32"
            ];
          };
        };

        # A bridge reads a file matrix-secrets renders, not anything in its own
        # unit, so a changed template re-renders and leaves the running bridge on
        # the old config: restart each consumer with what it is rendered from.
        systemd.services.podman-matrix-whatsapp.restartTriggers = [ bridgeConfig ];
        systemd.services.podman-matrix-linkedin.restartTriggers = [ linkedinConfig ];
        systemd.services.podman-matrix-synapse.restartTriggers = [
          whatsappRegistration
          linkedinRegistration
          doublePuppetRegistration
        ];

        environment.systemPackages = [
          link
          linkedinLink
        ];
      }

      {
        # ── the MCP servers ────────────────────────────────────────────────
        # matrix-bridge-mcp (our own repo, the flake input of that name): six
        # read-only tools over the bridged chats (transcribe sends a voice
        # note's audio to the gateway's `stt` and nothing more), as @reader, which no bridge
        # will send for. One instance per network (mcpInstances), each on the
        # LiteLLM gateway under its network's name and published through its
        # MCP route like the other servers, so the off-box `claude` key reaches
        # it; no other key is granted either.
        fleet.bridgeSubnets.${mcp.network} = mcp.subnet;

        virtualisation.oci-containers.containers = lib.mapAttrs (
          c: i:
          mkRootlessContainer {
            join = ownerOf c;
            image = imageOf mcpImage;
            imageStream = mcpImage;
            user = "${toString mcp.uid}:${toString mcp.uid}";
            environment = {
              MATRIX_NETWORK = i.network;
              NETWORK_NAME = i.name;
              MATRIX_DEVICE = i.device;
            }
            # transcribe: voice notes to text through the gateway's `stt` role,
            # with the matrix-mcp key (below), which reaches nothing else.
            // lib.optionalAttrs config.fleet.modules.litellm.enable {
              TRANSCRIBE_URL = "http://${mcp.litellmIp}:${toString mcp.litellmPort}/v1";
              TRANSCRIBE_MODEL = "stt";
            };
            environmentFiles = [ "${runDir}/${i.envFile}" ];
            # The socket only: Synapse's client API, nothing else of the stack.
            volumes = [ "${socketDir}:/socket:ro" ];
            dependsOn = [ "matrix-synapse" ];
            extraOptions = [
              "--cap-drop=ALL"
              "--read-only"
              "--init"
              # 384m: transcribe holds a voice note, its tmpfs copy and up to
              # 38 MB of decoded audio, plus ffmpeg beside it.
              "--memory=384m"
              "--memory-swap=384m"
              "--pids-limit=64"
            ];
          }
        ) mcpInstances;

      }

      # The gateway's half: a definition on litellm's declarations, so gated by
      # its switch (the module-system rule). One server per instance, named for
      # its network; WhatsApp's keeps the name, URL and token it was born with.
      (lib.mkIf config.fleet.modules.litellm.enable {
        fleet.services.connectors = {
          WhatsApp = {
            url = "http://matrix-mcp:${toString mcp.port}/mcp";
            authType = "bearer_token";
            authValue = "os.environ/${mcpInstances.matrix-mcp.litellmEnv}";
            description = "WhatsApp, read-only: list chats, read and search messages, fetch photos, PDFs and other files, transcribe voice notes";
            logoUrl = "https://cdn.jsdelivr.net/gh/homarr-labs/dashboard-icons/png/whatsapp.png";
            exposeRemotely = true;
          };
          LinkedIn = {
            url = "http://matrix-mcp-linkedin:${toString mcp.port}/mcp";
            authType = "bearer_token";
            authValue = "os.environ/${mcpInstances.matrix-mcp-linkedin.litellmEnv}";
            description = "LinkedIn messages, read-only: list conversations, read and search messages, fetch photos, PDFs and other files, transcribe voice notes";
            logoUrl = "https://cdn.jsdelivr.net/gh/homarr-labs/dashboard-icons/png/linkedin.png";
            exposeRemotely = true;
          };
        };

        # litellm dials each instance on the MCPs' bridge from the one address
        # their fences admit.
        fleet.networkRuns.${config.fleet.offers.ai-gateway.run}.attachments = [
          "${mcp.network}:ip=${mcp.litellmIp}"
        ];

        # transcribe's key: the `stt` role and nothing else, one key for every
        # instance (the ledger shows voice notes as matrix-mcp).
        fleet.services.gatewayClients.matrix-mcp = {
          models = [ "stt" ];
          consumers = lib.attrNames mcpInstances;
          consumerEnv = [ "TRANSCRIBE_API_KEY" ];
        };

        # The bearers litellm presents, each from its one minted value.
        systemd.services.matrix-mcp-litellm-token = mkSecretRender {
          description = "Render the matrix-mcp bearers for litellm";
          gates = [ "podman-${config.fleet.offers.ai-gateway.run}.service" ];
          after = [ "matrix-secrets.service" ];
          wants = [ "matrix-secrets.service" ];
          dir = mcpTokenDir;
          file = "${mcpTokenDir}/env";
          prep = lib.concatMapStrings (i: ''
            ${i.litellmEnv}=$(grep '^${i.tokenVar}=' ${lib.escapeShellArg secretsDir}/secrets.env | head -1 | cut -d= -f2-)
          '') (lib.attrValues mcpInstances);
          content = lib.concatMapStrings (i: ''
            ${i.litellmEnv}=''$${i.litellmEnv}
          '') (lib.attrValues mcpInstances);
        };
        virtualisation.oci-containers.containers.${config.fleet.offers.ai-gateway.run}.environmentFiles = [
          "${mcpTokenDir}/env"
        ];
      })
    ]
  );
}
