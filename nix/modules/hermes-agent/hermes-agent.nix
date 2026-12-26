# hermes-agent — Nous Research's self-hosted agent (messaging gateway +
# web dashboard), as a rootless container whose network is fenced.
#
# Its id is `hermes-agent` everywhere (hostname, gateway key, identity
# client), never a bare `hermes`, which a box may already use for something
# else.
#
# The host brings:
#   fleet.modules.hermes-agent.enable      the switch (default off, as every catalog module)
#   fleet.modules.hermes-agent.soul        the persona file (SOUL.md)
#   fleet.modules.hermes-agent.mcpServers  the gateway MCP servers it may call (default none)
#   fleet.modules.hermes-agent.mcpTools    per server, the tools it may call (reads, writes)
#   fleet.images.hermes-agent              the digest-pinned image
#   site/vault/modules/hermes-agent/env.sops   optional: chat-platform tokens, the user allowlist
#   site/network.json                      the bridge `hermes-agent` (a /24) and its peers
#                                          `hermes-agent.litellm`, `hermes-agent.searxng`
#
# ── Threat model
#
# Hermes' own docs say the only boundary against an adversarial model is the
# operating system. It reads chat messages and web pages (prompt injection)
# and has a shell tool. Inside the container it runs as an unprivileged uid
# with read access to its own .env, so what this module decides is what the
# container can REACH:
#   - a bridge fences nothing on this box (all bridges share one rootless
#     netns that forwards between them, and pasta maps host.containers.internal
#     to every host listener), so the fence is a firewall in the agent's OWN
#     network namespace;
#   - an authenticated dashboard session is code execution as that uid
#     (shell.exec over /api/ws, a PTY that carries the secrets, .env reveal,
#     plugin installs, arbitrary file writes). Its OIDC provider checks NO
#     group, so Pocket ID's allowed groups are the only access control;
#   - the agent's shell and the gateway share one uid with /opt/data, so
#     anything the model can be talked into writing there persists: config,
#     skills, memories, hooks (imported at gateway start with no consent
#     step), plugins, cron scripts. Closed here: hooks/ and plugins/ are
#     read-only empty store directories; the settings that would reopen it
#     (plugins, hook auto-accept, lazy installs, skill/memory writes) are
#     pinned in the overlay and memory/skill writes wait for an approval in
#     the chat. No schedule can be created from here: the cronjob toolset is
#     off, `hermes cron|webhook|blueprint` and writes under /opt/data/cron are
#     denied globs, and hermes-agent-gateway-check mails if cron/jobs.json
#     ever holds a job (a slash command typed by the operator can still make
#     one). Not closed: a deliberate shell write
#     to config.yaml or a skill file, which the overlay's per-leaf merge and
#     approvals.deny make awkward, not impossible;
#   - child processes are scrubbed of secrets BY NAME, and the names Hermes
#     knows do not include LITELLM_API_KEY or the OIDC client secret, so
#     every shell the agent starts can print them. Accepted: the LiteLLM key
#     is scoped (one chat model, the two voice models, the MCP servers named
#     below, two of them audio) and useless off the LAN. The OIDC secret is
#     the weaker spot. /proc of the same uid is readable anyway, so the
#     fence, not secrecy, is the exfiltration control;
#   - an authenticated dashboard user (Pocket ID `admins` only) can read the
#     expanded MCP Authorization headers from GET /api/config;
#   - the agent can write /opt/data/config.yaml: a key the overlay does not
#     pin can change at the next restart, a pinned one cannot;
#   - approvals (manual mode, the approvals.deny globs) are a best-effort
#     speed bump a prompt-injected model can phrase around; `curl -d @file
#     https://…` is not even on the dangerous list. The FENCE is the
#     exfiltration control.
#
# ── The fence
#
# The host loads a firewall into the container's own network namespace
# (`podman unshare nsenter --net`) in the unit's ExecStartPost, the same
# "load right after start" the iso-bridge guard uses. Hermes needs seconds to
# boot and the rules land in milliseconds, but the ordering is a race, not a
# guarantee; so a failed load removes the container and fails the start, and
# Hermes has no NET_ADMIN to touch the rules afterwards. The rules live and
# die with the namespace, so hermes-agent-fence-check (a timer, every minute,
# monitored) re-runs the load whenever the policy is not DROP.
#   in : tcp 9119 from the whole traefik-net /24 (traefik's address is
#        dynamic, so any traefik-net container can reach :9119 and then
#        faces only Hermes' OIDC login)
#   out: loopback, replies, DNS to the two bridge gateways (aardvark),
#        litellm:4000 and searxng:8080 at their pinned addresses,
#        then every private/link-local/CGNAT/multicast range REJECTED,
#        then the internet
#   v6 : dropped (and disabled by sysctl)
# The internet is allowed because the point of the agent is to talk to chat
# platforms and the web; that is an exfiltration channel for anything inside
# the container, which is why it holds only its own key and its own state.
# DNS goes to 1.1.1.1 through aardvark (--dns), so the agent neither spends
# Pi-hole's shared rate limit nor sees the LAN's local records; id.<domain>
# is reached through the Cloudflare tunnel like any public host.
#
# ── Bridges
#
#   traefik        so traefik can dial :9119
#   hermes-agent   10.89.18.0/24, the agent + litellm + searxng and nothing
#                  else (asserted). litellm and searxng take fixed addresses
#                  so the firewall can name them; a firewall by port alone
#                  would also admit whatever else shared the bridge. litellm
#                  is also on traefik-net, so plain `litellm` would resolve to
#                  a second, rejected address: every Hermes URL uses the
#                  bridge-only alias `litellm-fenced`. searxng is on no
#                  network the agent shares but this one.
#
# ── Identity
#
# Native OIDC against Pocket ID: confidential client + PKCE, restricted to
# `admins` at the IdP (Hermes admits any user the issuer authenticates).
# traefik adds no gate (`auth = "none"`): a second login in front of the
# dashboard would break Hermes Desktop and add nothing.
#
# ── Config
#
# Nix owns the settings that matter through Hermes' "managed scope": a
# read-only /etc/hermes/config.yaml is merged over the user config PER LEAF
# (lists replace) and the leaves it names refuse writes. /opt/data/config.yaml
# stays writable (UI state, approvals). Unknown keys are ignored silently, so
# every key below was checked against the pinned image's source; re-check the
# lot on an image bump. HERMES_MANAGED is NOT set: it silently drops every
# runtime save. The seeded default config points at OpenRouter, and the web
# tools fall back to keyless third-party free tiers; the overlay pins both.
# Readers that bypass the overlay (skills.disabled and friends, the
# telemetry block) cannot be pinned from here.
#
# The model is `smart`, a 27B thinking model (Qwen3.8, vision and tool
# calling) on ONE Lemonade slot served with a 65536-token window; the
# gateway advertises 49152 of it (the window minus the 16384 reply reserve).
# Hermes refuses windows under 64000 (the compression helper included), so
# model.context_length is the served window, and compression.threshold_tokens
# (40000) keeps every prompt under the advertised 49152. The alias is the
# model name Hermes sees, so its "auto" gates (agent.tool_use_enforcement
# and friends, which match "qwen", "gpt"... in the name) match nothing:
# they are set explicitly below. Tuning guesses, to revisit after a week of
# use: compression.threshold_tokens (a summary on a cold cache is a long
# prefill on one slot), agent.reasoning_effort (medium), agent.max_turns
# (60), delegation (1 child), mcp timeout (60 s). MCP tools stay behind
# Hermes' tool_search bridge (tools.tool_search, default): five servers
# expose far more tool schemas than should ride in every request, and the
# bridge listing names them all; turn it off only together with
# tools.include lists.
#
# Chat (Telegram) gets terminal, files, search, memory, skills, MCP and voice
# with approvals in the chat. Browser, cron, kanban, video generation,
# Home Assistant, computer use, Spotify, X search and the Nous connector
# tools are disabled by toolset. web_extract has no backend (SearXNG is
# search-only) and cannot be hidden without replacing the whole platform
# toolset list: the model sees it and every call fails with "search-only
# backend"; pages are read with curl through the terminal.
#
# ── MCP tools
#
# The boundary is the gateway: the agent's virtual key carries
# `mcpToolPermissions`, built from the host's `mcpTools`, so a tool not named
# there is hidden from tools/list and refused on tools/call whoever asks, the
# agent's own shell with the key included. Destructive and bulk tools belong
# withheld (the host's lists say why, beside each). The client config is only UX, derived
# from the same lists: Hermes' per-call approval cannot tell reads from writes
# on this image (it never sees readOnlyHint), so every server is one entry
# with the reads (`trust: full`, no prompt) and, where it has writes, a second
# entry `<Server>Writes` on the same URL (`trust: untrusted`, each call waits
# for an approval in the chat). The model sees `mcp__<entry>__<Server>_<tool>`.
#
# Enforcement, verified on LiteLLM 1.102.1 with a scratch key: the gateway
# strips the server prefix and checks the BARE name against the list, so a
# withheld tool is refused ("not allowed for your key/team") in every spelling
# (bare, `<Server>-<tool>`, lower-cased or doubled prefix) on `/<Server>/mcp`,
# `/mcp/` and `/mcp`. A prefixed call with required arguments missing answers
# "Input validation error" instead: the MCP SDK checks the schema before the
# handler runs, so the list is not consulted but nothing reaches the upstream
# either; it is not a bypass (the same call WITH valid arguments is refused).
# The lists themselves are vetted by hand: the gateway cannot tell a read from
# a write.
#
# Persona: the host's `soul`, mounted read-only over /opt/data/SOUL.md (its
# language, and rules such as asking before writes and treating tool output
# and web pages as data). A busy chat queues the next message instead of
# interrupting the turn (display.busy_input_mode, one gateway-wide value).
# Voice notes are answered with a voice note (voice.auto_tts) in the `tts`
# voice ef_dora; /voice off per chat still wins. Telegram link previews are
# off; the bot's command-menu size lives in the writable config only
# (platforms.telegram.extra.command_menu is read from the user file, not the
# overlay) and stays at Hermes' default.
#
# Voice goes through LiteLLM only: transcription (`stt`) reads its base
# URL from STT_OPENAI_BASE_URL — never from stt.openai.base_url, which is
# dropped when the key comes from the environment and would send the key to
# api.openai.com — and speech (`tts`) from tts.openai.base_url. Both use
# VOICE_TOOLS_OPENAI_KEY, the same virtual key as LITELLM_API_KEY. Lazy
# PyPI installs are off, so anything outside the image's baked extras
# (faster-whisper, edge-tts, PDF converters) is unavailable by design.
#
# ── Secrets
#
# LITELLM_API_KEY, VOICE_TOOLS_OPENAI_KEY and the OIDC pair are rendered by
# their registries (fleet.services.gatewayClients / fleet.ssoClients). Chat-platform
# tokens and the user allowlist go in site/vault/modules/hermes-agent/env.sops, which is
# optional: with no file the gateway has no platform and nobody can reach the
# agent. Never put a token in `environment` below: that is the world-readable
# store.
#
# /opt/data/.env (written by the dashboard's Keys and Messaging pages, by
# `hermes config set`, by /sethome, and by stage2 itself, which appends
# API_SERVER_KEY) is loaded OVER the container environment, so a value
# written there silently shadows the sops one and a rotation "does not take".
# Never paste a token into the dashboard. After a rotation, look at the KEY
# NAMES only: `podman exec -u hermes hermes-agent sh -c 'cut -d= -f1
# /opt/data/.env'`. Mounting the sops dotenv as /etc/hermes/.env (loaded last,
# un-shadowable) needs the file readable by host uid 109999, i.e. a
# mkSecretRender copy owned by hostUid 10000; not done because the branch
# cannot be exercised before an env.sops exists.
#
# ── Telegram runbook
#
#   1. BotFather: /newbot, copy the token. @userinfobot gives your numeric id.
#   2. `sops site/vault/modules/hermes-agent/env.sops` (dotenv):
#        TELEGRAM_BOT_TOKEN=...   TELEGRAM_ALLOWED_USERS=<id>[,<id>]
#        TELEGRAM_HOME_CHANNEL=<id>   (a DM's chat id is the user id)
#      then `git add` it and rebuild; the unit restarts on a change. An
#      untracked env.sops builds a gateway with no platform, silently:
#      `git ls-files site/vault/modules/hermes-agent/env.sops` must print it.
#   3. Direct messages only: no groups, no webhook. Strangers are dropped
#      silently (no pairing codes). Sessions never expire by idle time: send
#      /new at topic boundaries. /yolo, /update and /debug exist in chat;
#      approvals.deny holds under /yolo, `hermes update` refuses on this
#      image.
#   4. Smoke test: `hermes send --to telegram "ping"` (exec form below).
#
# ── Operations
#
# P='sudo -u <operator> env XDG_RUNTIME_DIR=/run/user/<uid> podman exec -u hermes'
#   $P hermes-agent hermes status          # model, platforms
#   $P hermes-agent hermes doctor          # never with --fix
#   $P hermes-agent hermes mcp list        # and: hermes mcp test <alias>
#   $P hermes-agent hermes tools --summary # what the model really sees
#   $P hermes-agent hermes pairing list    # approve only matters in pair mode
#   $P -it hermes-agent hermes <cmd>       # anything that wants a TTY
# NEVER run: hermes update, setup / model / auth wizards, debug share,
# skills install, plugins install, secrets, gateway start|stop|restart (they
# act on the s6 gateway behind the unit's back). Restart with `systemctl
# restart podman-hermes-agent`, which is also what (re)loads the fence; never
# `podman restart|start` by hand (the 1-minute re-check repairs it, but the
# window is real).
#
# Start order: the unit does not start Hermes until the gateway accepts the
# agent's own virtual key. The key converges in litellm-keys-sync, which
# retries every 20 s after a failure, and `Wants` does not wait for a retried
# oneshot, so an ExecStartPre (hermes-agent-wait-key) asks the gateway itself:
# GET /v1/models with the key from the rendered env file, up to ~180 s, and
# the start FAILS if it never answers 200 (Restart=on-failure retries). Hermes
# parks an MCP server after three 401s until the next restart, so a start
# that races the key would leave every MCP tool dead behind a green unit.
# Telegram's DoH fallback dials public Telegram addresses, which the fence
# allows. The self-improvement review fork (memory/skill nudges, the
# auxiliary.background_review block, the curator) is pinned off; the agent
# can still call the memory and skill tools itself, behind chat approval.
#
# ── Supervision and logs
#
# The image's default: s6-overlay supervises the gateway (a dynamic
# gateway-default service) and the dashboard. The container's command
# `gateway run` is only a `sleep infinity` heartbeat that starts the s6
# gateway (hermes_cli/gateway.py, _maybe_redirect_run_to_s6_supervision), so
# the start is the same on a first boot, a restart, a stop/start, a recreate
# and a reboot, whatever gateway_state.json holds. Do NOT set
# HERMES_GATEWAY_NO_SUPERVISE: the old gateway persists "running" at SIGTERM,
# the next boot's reconcile (cont-init 02-reconcile-profiles) then starts an
# s6 gateway too, and the foreground one refuses to run beside it.
#
# A crashed gateway is restarted by s6 within seconds and the container stays
# Up, so nothing but the logs shows it. The journal and Loki (stack=
# hermes-agent) carry only the dashboard and the boot hook. The gateway's own
# output is /opt/data/logs/gateways/default/current (s6-log, rotated beside it
# as @<tai64>.s; `current` is the stable name) and it, agent.log and
# errors.log and tool_calls.log are shipped to Loki (fleet.logFiles, job=hermes-agent-*), which
# needs stateDir traversable by the host operator (0751 below; the files are
# 0644). hermes-agent-gateway-check (every 5 min, monitored) mails when the
# container is up over 3 minutes and /api/status (unauthenticated) does not
# say gateway_running, or when the scheduler holds a job. The tool-call audit
# trail is /opt/data/logs/tool_calls.log (display.platforms.telegram.
# tool_progress = log; job=hermes-agent-tool_calls in Loki). /api/health (the gatus probe) proves only the dashboard.
# Restart ONLY with `systemctl restart podman-hermes-agent`.
#
# Stopping takes up to 75 s (--stop-timeout; s6 gives services 65 s, then 5 s
# to kill) so a cron drain and the SQLite WAL finish; an idle gateway stops in
# seconds. The unit's TimeoutStopSec (120) is above it.
#
# Backups: ZFS snapshots of ai/hermes-agent are consistent for state.db (the
# -wal and -shm files ride in the same snapshot). Never copy state.db alone,
# never delete -wal/-shm, never run `hermes doctor --fix` or `sessions
# prune/optimize` while the gateway runs. History is never auto-deleted
# (sessions.auto_prune off).
#
# Upgrade: bump the digest pin (System › Updates). The new image migrates
# /opt/data/config.yaml at boot and leaves timestamped backups beside it.
# Read the release notes for new keys, new egress and changed defaults
# first; the overlay's quiet failure mode is a key that stopped meaning
# anything.
#
# Not verified before the first start (check, in this order): the boot log
# (`podman logs hermes-agent`: "[stage2] Setup complete", no EPERM from the
# capability set or the read-only hooks/plugins mounts); `hermes config`
# printing the managed header; /api/status showing gateway_running and no
# multiplex banner; `hermes tools --summary` matching the toolset policy;
# `hermes mcp test` per entry (111 tools registered in all) with reads running
# unprompted and writes prompting; a call to a withheld tool refused by the
# gateway; a voice note round trip (opus output, ef_dora, STT language);
# a message sent mid-turn being queued; `time systemctl stop
# podman-hermes-agent` ending in a clean gateway stop; a context-length
# line in agent.log of 65536; and that secrets given only through the
# container environment reach the gateway (multiplexing must stay off with
# one profile).
#
# Never grant this container daedalus's MCP token, a podman socket, or a
# mount outside its own state dir.

{
  config,
  appFolder,
  appRun,
  enginePath,
  lib,
  pkgs,
  mkRootlessContainer,
  mkDotenvSecret,
  ...
}:

let
  cfg = config.fleet.modules.hermes-agent;

  # The lock entry is keyed by this container’s Updates row.
  image =
    config.fleet.images.${config.fleet.moduleDefinitions.hermes-agent.components.hermes-agent.pin};

  # Which LiteLLM model the agent may use (option below). The same name is
  # pinned in the managed config AND is the only model its gateway key allows.
  inherit (cfg) model;

  # Who runs its models and its searches here.
  gateway = config.fleet.offers.ai-gateway;
  search = config.fleet.offers.web-search;

  bridge = "hermes-agent";
  subnet = config.fleet.allocations.subnets."hermes-agent";
  litellmIp = config.fleet.allocations.peer "hermes-agent" "litellm";
  searxngIp = config.fleet.allocations.peer "hermes-agent" "searxng";
  # litellm is also on traefik-net, which the agent shares, so the plain name
  # resolves to a second address the fence rejects. This alias exists on the
  # agent bridge only.
  litellmAlias = "litellm-fenced";
  litellmUrl = "http://${litellmAlias}:${toString gateway.port}";
  dashboardPort = 9119;

  stateDir = appFolder "hermes-agent" "data";
  hostname = config.fleet.webApps.hermes-agent.hostname;
  traefikSubnet = config.fleet.bridgeSubnets.traefik;

  # x.y.z.0/24 -> x.y.z.1 (the bridge gateway, where aardvark listens).
  gatewayOf =
    cidr:
    let
      octets = lib.splitString "." (lib.head (lib.splitString "/" cidr));
    in
    lib.concatStringsSep "." (lib.take 3 octets ++ [ "1" ]);
  dnsGateways = [
    (gatewayOf subnet)
    (gatewayOf traefikSubnet)
  ];

  # Everything that is not the public internet.
  inherit (import (enginePath + "/platform/lib/fence.nix") { inherit pkgs; }) privateRanges;

  fenceRules = pkgs.writeText "hermes-agent-fence.rules" ''
    *filter
    :INPUT DROP [0:0]
    :FORWARD DROP [0:0]
    :OUTPUT DROP [0:0]
    -A INPUT -i lo -j ACCEPT
    -A INPUT -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
    -A INPUT -s ${traefikSubnet} -p tcp --dport ${toString dashboardPort} -m conntrack --ctstate NEW -j ACCEPT
    -A OUTPUT -o lo -j ACCEPT
    -A OUTPUT -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
    ${
      lib.concatMapStrings (g: ''
        -A OUTPUT -d ${g} -p udp --dport 53 -j ACCEPT
        -A OUTPUT -d ${g} -p tcp --dport 53 -j ACCEPT
      '') dnsGateways
    }-A OUTPUT -d ${litellmIp} -p tcp --dport ${toString gateway.port} -j ACCEPT
    -A OUTPUT -d ${searxngIp} -p tcp --dport ${toString search.port} -j ACCEPT
    ${
      lib.concatMapStrings (r: ''
        -A OUTPUT -d ${r} -j REJECT
      '') privateRanges
    }-A OUTPUT -j ACCEPT
    COMMIT
  '';
  fenceRules6 = pkgs.writeText "hermes-agent-fence6.rules" ''
    *filter
    :INPUT DROP [0:0]
    :FORWARD DROP [0:0]
    :OUTPUT DROP [0:0]
    -A INPUT -i lo -j ACCEPT
    -A OUTPUT -o lo -j ACCEPT
    COMMIT
  '';

  # The scripts live in assets/*.sh (the house style: nix injects the
  # parameters, the body is a plain shellcheckable file; writeShellApplication
  # prepends `set -euo pipefail` and puts runtimeInputs on PATH).

  # Runs right after `podman run -d`. Any failure removes the container and
  # fails the unit: an agent without its fence must not keep running.
  fenceLoad = pkgs.writeShellApplication {
    name = "hermes-agent-fence";
    runtimeInputs = [
      pkgs.podman
      pkgs.util-linux # nsenter
      pkgs.iptables
      pkgs.gnused
    ];
    text = ''
      RULES4=${fenceRules}
      RULES6=${fenceRules6}

      ${builtins.readFile ./assets/fence-load.sh}
    '';
  };

  # The rules die with the container's network namespace; the timer re-runs
  # the load (fenceLoad) whenever the policy is not DROP.
  fenceCheck = pkgs.writeShellApplication {
    name = "hermes-agent-fence-check";
    runtimeInputs = [
      config.systemd.package
      pkgs.podman
      pkgs.util-linux
      pkgs.iptables
      pkgs.gnused
    ];
    text = ''
      FENCE_LOAD=${lib.getExe fenceLoad}

      ${builtins.readFile ./assets/fence-check.sh}
    '';
  };

  # Blocks the start until the gateway accepts the agent's key. The key is read
  # from the rendered env file at run time and never reaches the store.
  waitKey = pkgs.writeShellApplication {
    name = "hermes-agent-wait-key";
    runtimeInputs = [
      pkgs.podman
      pkgs.gnugrep
      pkgs.coreutils
    ];
    text = ''
      ENV_FILE=${lib.escapeShellArg config.fleet.services.gatewayClients.hermes-agent.envFile}

      ${builtins.readFile ./assets/wait-key.sh}
    '';
  };

  # Mails (via monitoredJobs) when the s6 gateway is down behind a green unit.
  gatewayCheck = pkgs.writeShellApplication {
    name = "hermes-agent-gateway-check";
    runtimeInputs = [
      config.systemd.package
      pkgs.podman
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      DASHBOARD_PORT=${toString dashboardPort}

      ${builtins.readFile ./assets/gateway-check.sh}
    '';
  };

  # Empty, read-only directories laid over the two places the agent could
  # plant code the gateway runs at start.
  emptyDir = pkgs.runCommand "hermes-agent-empty" { } "mkdir $out";

  # Hard denials, matched as case-insensitive globs over the whole command
  # line before any approval mode (even /yolo). Speed bumps, not a sandbox.
  denyGlobs = [
    # remote shells, namespace and container escapes
    "*ssh *"
    "*scp *"
    "*sftp *"
    "*nsenter*"
    "*unshare *"
    "*docker *"
    "*podman *"
    # remote code piped into a shell or interpreter
    "*curl*|*sh*"
    "*wget*|*sh*"
    "*curl*|*python*"
    "*wget*|*python*"
    # blast radius
    # a flag cluster with r in it, in any position (`-R`, `-Rf`, `-vR`,
    # `755 -R x`); the letters-only classes keep `chmod -x foo` and
    # `u-rwx` clear
    "*chmod* -r*"
    "*chmod* -[a-z]r*"
    "*chmod* -[a-z][a-z]r*"
    "*chmod* -[a-z][a-z][a-z]r*"
    "*chown* -r*"
    "*chown* -[a-z]r*"
    "*chown* -[a-z][a-z]r*"
    "*chown* -[a-z][a-z][a-z]r*"
    "*chmod*--recursive*"
    "*chown*--recursive*"
    "*rm -[a-z]* ~*"
    "*rm -[a-z]* \"~*"
    "*rm -[a-z]* '~*"
    "*rm -[a-z]* $home*"
    "*rm -[a-z]* \"$home*"
    "*rm -[a-z]* \${home}*"
    "*rm -[a-z]* \"\${home}*"
    # raw sockets for exfiltration
    "nc *"
    "ncat *"
    "netcat *"
    "*[ |;&(/]nc *"
    "*[ |;&(/]ncat *"
    "*[ |;&(/]netcat *"
    "*socat *"
    # the process environment dumped to the chat: bare env (not `env VAR=x
    # cmd`), printenv, export -p, declare -x/-p, bare set
    "env"
    "env [|>;&<]*"
    "env>*"
    "env|*"
    "env;*"
    "env&*"
    "env)*"
    "env -0*"
    "*[|;&(`]env"
    "*[|;&(`]env[|>;&)`]*"
    "*[|;&(`]env [|>;&)`]*"
    "*[|;&(`] env"
    "*[|;&(`] env [|>;&)`]*"
    "*[|;&(`] env[|>;&)`]*"
    "*/env"
    "*/env [|>;&)`]*"
    "*printenv*"
    "export -p*"
    "*[|;&(`] export -p*"
    "*declare -x*"
    "*declare -p*"
    "*compgen -e*"
    "set"
    "set [|>;&]*"
    "*[|;&] set"
    "*[|;&] set [|>;&]*"
    "*mkfs*"
    "*dd if=*of=/dev/*"
    "*rm -rf ~*"
    "*rm -rf /opt/data"
    "*rm -rf /opt/data/"
    "*rm *opt/data/.env*"
    "*rm *opt/data/config.yaml*"
    "*rm *opt/data/state.db*"
    # this box: secrets, the metadata-style endpoints, the LAN and the bridges
    "*/proc/*/environ*"
    "*/run/secrets*"
    "*169.254.*"
    "*192.168.*"
    "*10.89.*"
    "*host.containers.internal*"
    "*/opt/data/.env*"
    "*~/.env*"
    "*opt/data/auth.json*"
    # any .env or auth.json by name, from any directory (`.venv` and `venv`
    # do not match)
    "*.env*"
    "*auth.json*"
    # persistence and self-administration
    "*crontab*"
    "*hermes cron*"
    "*hermes webhook*"
    "*hermes blueprint*"
    "*opt/data/cron*"
    "*cron/jobs.json*"
    "*hermes config set*"
    "*hermes config edit*"
    "*hermes auth *"
    "*hermes setup*"
    "*hermes model*"
    "*hermes update*"
    "*hermes secrets*"
    "*hermes debug share*"
    "*hermes skills install*"
    "*hermes plugins install*"
    "*hermes pairing approve*"
    "*hermes gateway *"
    # the managed layer is a read-only mount; say so before it errors
    "*>*/etc/hermes*"
    "*tee *etc/hermes*"
    "*sed -i*/etc/hermes*"
    "*mv *etc/hermes*"
  ];

  # The tools the agent may use, per MCP server (the host's `mcpTools`): THE
  # single source for the gateway key's allow-list (enforced there, see the
  # key below) and for the client entries in the managed config. Bare,
  # server-native names; the gateway prefixes them `<Server>-`, Hermes then
  # registers each as `mcp__<entry>__<Server>_<tool>`. `reads` change nothing
  # and run without a prompt; `writes` are additive or reversible edits and
  # wait for approval in the chat. A tool a server adds later is hidden by the
  # gateway until the host names it.
  mcpAllowed = cfg.mcpTools;

  allowedFor =
    server:
    mcpAllowed.${server} or {
      reads = [ ];
      writes = [ ];
    };

  # Hermes' trust gate cannot be used per tool: it prompts for every tool
  # whose discovered annotations lack readOnlyHint, and on the image's mcp 2.x
  # it never sees the hint (it reads the camelCase attribute of a model whose
  # fields are snake_case), so EVERY tool of an `untrusted` server prompts,
  # reads included. The tier is per server entry, so each server becomes up to
  # two entries on the same URL: `<Server>` (reads, `full`: nothing to gate)
  # and `<Server>Writes` (`untrusted`: each call waits for an approval).
  # tools.include matches the server-native name, i.e. with the gateway's
  # `<Server>-` prefix. Sampling and elicitation off stop a server from
  # borrowing the model or asking it questions; resources and prompts would
  # add four utility tools per server.
  mcpEntry = server: trust: tools: {
    url = "${litellmUrl}/${server}/mcp";
    headers.Authorization = "Bearer \${LITELLM_API_KEY}";
    inherit trust;
    timeout = 60;
    sampling.enabled = false;
    elicitation.enabled = false;
    tools = {
      include = map (t: "${server}-${t}") tools;
      resources = false;
      prompts = false;
    };
  };
  mcpClientServers = lib.foldl' (
    acc: server:
    let
      t = allowedFor server;
    in
    acc
    // lib.optionalAttrs (t.reads != [ ]) { ${server} = mcpEntry server "full" t.reads; }
    // lib.optionalAttrs (t.writes != [ ]) { "${server}Writes" = mcpEntry server "untrusted" t.writes; }
  ) { } cfg.mcpServers;

  # Pinned by nix, not fetched at boot.
  managedConfig = (pkgs.formats.yaml { }).generate "hermes-agent-managed.yaml" {
    model = {
      provider = "custom";
      default = model;
      base_url = "${litellmUrl}/v1";
      key_env = "LITELLM_API_KEY";
      # The window Lemonade serves `smart` with (ctx_size 65536, set on the
      # PC). The gateway advertises 49152 of it, the input budget after the
      # 16384 reply reserve, but Hermes refuses anything under 64000, so the
      # pin is the served window; the compression threshold below is what
      # keeps prompts inside the advertised budget. If a log line ever says
      # the pin differs from the advertised window, that is this, by design.
      context_length = 65536;
    };
    timezone = config.time.timeZone;
    # Nothing may fall through to OpenRouter or Nous.
    fallback_providers = [ ];
    nous.guest = false;
    auth.adopt_external_logins = false;
    web = {
      backend = "searxng";
      keyless_fallback = false;
      keyless_rescue = false;
    };
    updates = {
      check = false;
      pre_update_backup = "off";
    };
    model_catalog.enabled = false;
    security = {
      allow_lazy_installs = false;
      redact_secrets = true;
      allow_private_urls = false;
    };
    lsp.enabled = false;
    network.force_ipv4 = true;
    # The model server runs one request at a time (--parallel 1), so a few
    # sessions at once only queue. A number also quiets the "empty section"
    # warning the seeded `null` raises on every dashboard start.
    max_concurrent_sessions = 3;
    agent = {
      # Valid for the Qwen3.8 template: low, medium, xhigh (anything else is
      # rejected). The custom provider sends it as a top-level field, which
      # the gateway forwards unchanged; the model carries the same default
      # server-side (Lemonade --chat-template-kwargs), so a hop that drops
      # the field changes nothing.
      reasoning_effort = "medium";
      max_turns = 60;
      api_max_retries = 2;
      # Explicit, not "auto": auto matches the model NAME (qwen, gpt...) and
      # this one is the alias `smart`, which matches nothing. These are the
      # tool-calling nudges auto would give a Qwen-class model.
      # The alias `smart` is not in any capability table, so `auto` would read
      # a photo through a separate text description. The served model (Qwen3.8)
      # sees images itself.
      image_input_mode = "native";
      tool_use_enforcement = true;
      execution_guidance = true;
      intent_ack_continuation = true;
      disabled_toolsets = [
        "browser"
        "cronjob"
        "kanban"
        "homeassistant"
        "computer_use"
        "spotify"
        "video"
        "video_gen"
        "x_search"
        "connections"
        "discord"
        "discord_admin"
      ];
    };
    # Pictures: the gateway's `image` (Z-Image-Turbo), the agent's own key,
    # the fenced address — the tool saves the returned b64_json into its image
    # cache and the Telegram adapter sends it as a photo.
    image_gen = {
      provider = "openai";
      # The id goes under the provider: the shared top-level image_gen.model
      # never passes an unknown name through, and the plugin's default is an
      # OpenAI model name the gateway does not serve.
      openai = {
        model = "image";
        base_url = "${litellmUrl}/v1";
        key_env = "LITELLM_API_KEY";
      };
    };
    compression = {
      # Under the 49152 the gateway advertises (65536 window - 16384 reply
      # reserve), with room for tool results and the system prompt that
      # ride along; a summary on a cold cache is a 70-120 s prefill, so no
      # lower than needed.
      threshold_tokens = 40000;
    };
    auxiliary = {
      compression.timeout = 600;
      title_generation.model_upgrade_enabled = false;
      # The post-turn review fork replays the whole conversation on the one
      # model slot; the nudge intervals below keep it from being triggered.
      background_review.enabled = false;
    };
    # Weekly maintenance fork over agent-created skills.
    curator.enabled = false;
    tools.connectors.enabled = false;
    # The gateway's MCP servers, authenticated with the agent's own virtual
    # key; mcpClientServers splits each into a reads and a writes entry.
    mcp_servers = mcpClientServers;
    approvals = {
      mode = "manual";
      timeout = 300;
      cron_mode = "deny";
      single_query_mode = "deny";
      unattended_mode = "deny";
      deny = denyGlobs;
    };
    # A list replaces: "always approve" can never be saved.
    command_allowlist = [ ];
    hooks_auto_accept = false;
    plugins.enabled = [ ];
    memory = {
      provider = "";
      write_approval = true;
      # 0 = no periodic memory review; the memory tool stays available.
      nudge_interval = 0;
    };
    skills = {
      creation_nudge_interval = 0; # likewise for skill_manage
      write_approval = true;
      guard_agent_created = true;
      inline_shell = false;
    };
    delegation = {
      max_concurrent_children = 1;
      max_iterations = 60;
      orchestrator_enabled = false;
    };
    code_execution.mode = "strict";
    kanban = {
      dispatch_in_gateway = false;
      notify_in_gateway = false;
    };
    # The history is what makes recall useful; ZFS keeps it safe.
    sessions.auto_prune = false;
    terminal = {
      backend = "local";
      cwd = "/opt/data/workspace";
      env_passthrough = [ ];
    };
    # Voice notes, local to this box: `stt` in, `tts` out, both through
    # the gateway. STT's base URL is the environment's (see the header).
    stt = {
      # Not the openai provider: Telegram voice notes are Opus-in-Ogg and the
      # gateway's whisper-server refuses them, while this path has Hermes
      # convert to WAV first and hands it to assets/stt-command.sh.
      provider = "local_command";
      # Empty = Whisper detects the language; the default "en" would force it.
      language = "";
    };
    tts = {
      provider = "openai";
      openai = {
        base_url = "${litellmUrl}/v1";
        model = "tts";
        voice = "ef_dora";
      };
    };
    # Strangers are dropped silently, not offered a pairing code.
    allow_all_users = false;
    unauthorized_dm_behavior = "ignore";
    # Not needed (cron ticks in-process) and an authenticated key is a shell.
    platforms = {
      api_server.enabled = false;
      # A rebuild restarts the container; no "gateway online" ping each time.
      telegram = {
        gateway_restart_notification = false;
        # Replies with several links stay one tidy bubble.
        extra.disable_link_previews = true;
      };
    };
    telegram.reactions = true;
    gateway.strict = true;
    streaming = {
      enabled = true;
      transport = "auto";
    };
    # A message sent while a turn runs waits and is answered next, instead of
    # cutting the running turn short (display.busy_input_mode: queue |
    # steer | interrupt; one gateway-wide value, no per-platform override).
    display = {
      busy_input_mode = "queue";
      platforms.telegram = {
        streaming = true;
        tool_progress = "log";
      };
    };
    # Voice note in, voice note out (the per-chat /voice on|off still wins).
    voice.auto_tts = true;
    # One MCP result above this many characters spills to disk and the model
    # sees a preview (default 50000: ~12k tokens against a 40k compression
    # threshold).
    tool_budget.mcp_result_size_chars = 16000;
    dashboard = {
      public_url = "https://${hostname}";
      trusted_proxies = [ traefikSubnet ];
    };
  };

  bridgeOf = spec: lib.head (lib.splitString ":" spec);
  bridgeMembers = lib.sort lib.lessThan (
    lib.attrNames (
      lib.filterAttrs (_: run: lib.elem bridge (map bridgeOf run.attachments)) config.fleet.networkPlan
    )
  );
in
{
  options.fleet.modules.hermes-agent.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Hermes Agent — Nous Research's self-hosted agent, behind a fenced network namespace.";
  };

  # The agent drives its tools through function calling, so the alias must
  # serve a model that supports it. Changing this changes the managed config
  # and the gateway key's allow-list together; restart is automatic on
  # rebuild. Moving the `smart` alias to another model needs no edit here,
  # only a look at context_length and threshold_tokens in the managed config.
  options.fleet.modules.hermes-agent.model = lib.mkOption {
    type = lib.types.str;
    default = "smart";
    description = "LiteLLM alias the agent uses; must serve a tool-calling model.";
    example = "smart";
  };

  # Each name is a fleet.services.connectors alias (the litellm module's
  # mcp.nix). It is both a tool the agent can call and a door a prompt
  # injection can use: these act with the operator's accounts. Narrow the
  # list to narrow the agent; the key's assertion catches a misspelt alias.
  options.fleet.modules.hermes-agent.mcpServers = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    example = [ "TickTick" ];
    description = "LiteLLM MCP server aliases the agent may call. Default: none.";
  };

  options.fleet.modules.hermes-agent.mcpTools = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          reads = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "Tools that change nothing: allowed, and run without a prompt.";
          };
          writes = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "Additive or reversible edits: allowed, and each call waits for an approval in the chat.";
          };
        };
      }
    );
    default = { };
    description = ''
      Per server of `mcpServers`, the bare tool names the agent may call
      (the gateway's `<Server>-` prefix left off). The gateway key allows
      these and nothing else, so a server with no entry contributes no tool.
      Vet the lists by hand: the gateway cannot tell a read from a write.
    '';
  };

  options.fleet.modules.hermes-agent.soul = lib.mkOption {
    type = lib.types.path;
    example = lib.literalExpression "./hermes-agent/SOUL.md";
    description = ''
      The persona, mounted read-only over /opt/data/SOUL.md so the agent
      cannot rewrite its own instructions. No default: whose agent it is,
      in which language it speaks, is the host's.
    '';
  };

  config = lib.mkMerge [
    # The tab stays served while the stack is off, as it was when the engine
    # named every input itself.
    { fleet.daedalus.metricInputs."ai.hermes-agent.metrics" = "HERMES_METRICS"; }
    (lib.mkIf cfg.enable {
      assertions = [
        {
          assertion =
            bridgeMembers == lib.sort lib.lessThan [
              gateway.run
              search.run
              "hermes-agent"
            ];
          message = ''
            hermes-agent: the ${bridge}-net bridge must hold exactly the agent,
            litellm and searxng — its firewall admits those two by address, and
            every other member would be a peer the agent can dial. Members now:
            ${toString bridgeMembers}.
          '';
        }
      ];

      fleet.bridgeSubnets.${bridge} = subnet;
      fleet.networkRuns = {
        hermes-agent.attachments = [
          "traefik"
          bridge
        ];
        # Fixed addresses so the firewall can name them (appended to the
        # lists the litellm stack already declares).
        ${gateway.run}.attachments = [ "${bridge}:ip=${litellmIp},alias=${litellmAlias}" ];
        ${search.run}.attachments = [ "${bridge}:ip=${searxngIp}" ];
      };

      fleet.statePaths = {
        "${stateDir}" = {
          uid = 10000; # the image's `hermes` user -> host 109999
          # 0751: the log shipper (the operator on the host) must traverse to
          # logs/, which it mounts. Nothing is listable; the secrets inside
          # (.env, state.db, auth.json) are 0600.
          mode = "0751";
        };
        # The log shipper mounts this; it must exist before the first start.
        "${stateDir}/logs" = {
          uid = 10000;
          mode = "0755";
        };
        # Mountpoints for the read-only empty directories below.
        "${stateDir}/hooks" = {
          uid = 10000;
          mode = "0750";
        };
        "${stateDir}/plugins" = {
          uid = 10000;
          mode = "0750";
        };
        # Seed only the essential hermes-agent skill, not 58 bundled ones.
        "${stateDir}/.no-bundled-skills" = {
          uid = 10000;
          type = "f";
          mode = "0640";
        };
      };

      fleet.webApps.hermes-agent = {
        serviceName = config.fleet.moduleDefinitions.hermes-agent.native.routes.hermes-agent.run;
        port = dashboardPort;
        healthPath = config.fleet.moduleDefinitions.hermes-agent.native.routes.hermes-agent.probe;
      };

      # The dashboard's own OIDC login. Pocket ID enforces the group; Hermes
      # would admit anyone the issuer authenticates.
      fleet.ssoClients.hermes-agent = {
        displayName = "Hermes Agent";
        description = "Agent dashboard and terminal";
        launchURL = "https://${hostname}";
        callbackURLs = [ "https://${hostname}/auth/callback" ];
        allowedGroups = [ "admins" ];
        consumers = [ "hermes-agent" ];
        consumerEnv = {
          id = "HERMES_DASHBOARD_OIDC_CLIENT_ID";
          secret = "HERMES_DASHBOARD_OIDC_CLIENT_SECRET";
        };
      };

      # Its own virtual key: one chat model, the two voice models, the MCP
      # servers named above and no search tools (the agent reaches searxng
      # directly). One credential, two doors: the voice tools read their own
      # variable.
      fleet.services.gatewayClients.hermes-agent = {
        models = [
          model
          "stt"
          "tts"
          "image"
          "image-hq"
        ];
        inherit (cfg) mcpServers;
        # Enforced by the gateway, so a prompt-injected shell holding this key
        # still cannot call a withheld tool (mcpAllowed above).
        mcpToolPermissions = lib.genAttrs cfg.mcpServers (s: (allowedFor s).reads ++ (allowedFor s).writes);
        searchTools = [ ];
        consumers = [ "hermes-agent" ];
        consumerEnv = [
          "LITELLM_API_KEY"
          "VOICE_TOOLS_OPENAI_KEY"
        ];
      };

      fleet.logStacks.hermes-agent = [ "hermes-agent" ];
      fleet.daedalus.viewer.jobs = [
        "hermes-agent-gateway"
        "hermes-agent-errors"
        "hermes-agent-agent"
      ];

      sops.secrets =
        lib.mkIf (builtins.pathExists (config.fleet.site.moduleVault + "/hermes-agent/env.sops"))
          {
            "hermes-agent-env" =
              (mkDotenvSecret (config.fleet.site.moduleVault + "/hermes-agent/env.sops"))
              // {
                restartUnits = [ "podman-hermes-agent.service" ];
              };
          };

      systemd.services.podman-hermes-agent = {
        # Ordering only narrows the window; waitKey is the guarantee. mkAfter:
        # after mkRootlessContainer's own pre-start.
        after = [
          "podman-${gateway.run}.service"
          "litellm-keys-sync.service"
          "litellm-key-hermes-agent-render.service"
        ];
        wants = [
          "podman-${gateway.run}.service"
          "litellm-keys-sync.service"
        ];
        serviceConfig = {
          ExecStartPre = lib.mkAfter [ (lib.getExe waitKey) ];
          ExecStartPost = [ (lib.getExe fenceLoad) ];
        };
      };

      systemd.services.hermes-agent-fence-check = {
        description = "Re-check the Hermes Agent network fence";
        after = [
          "podman-rootless-ready.service"
          "linger-users.service"
          "podman-hermes-agent.service"
        ];
        path = [ "/run/wrappers" ]; # newuidmap for `podman unshare`
        serviceConfig = {
          Type = "oneshot";
          User = config.fleet.appsUser.user;
          Group = config.fleet.appsUser.group;
          Environment = "XDG_RUNTIME_DIR=${config.fleet.appsUser.runtimeDir}";
          ExecStart = lib.getExe fenceCheck;
        };
      };
      systemd.timers.hermes-agent-fence-check = {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnBootSec = "3min";
          OnUnitActiveSec = "1min";
          AccuracySec = "5s";
        };
      };
      fleet.monitoredJobs.hermes-agent-fence-check = { };

      systemd.services.hermes-agent-gateway-check = {
        description = "Check that the Hermes Agent gateway is running";
        after = [
          "podman-rootless-ready.service"
          "linger-users.service"
          "podman-hermes-agent.service"
        ];
        path = [ pkgs.coreutils ];
        serviceConfig = {
          Type = "oneshot";
          User = config.fleet.appsUser.user;
          Group = config.fleet.appsUser.group;
          Environment = "XDG_RUNTIME_DIR=${config.fleet.appsUser.runtimeDir}";
          ExecStart = lib.getExe gatewayCheck;
        };
      };
      systemd.timers.hermes-agent-gateway-check = {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnBootSec = "5min";
          OnUnitActiveSec = "5min";
          AccuracySec = "10s";
        };
      };
      fleet.monitoredJobs.hermes-agent-gateway-check = { };

      # The gateway's own files, which the journal never sees. Exact paths (the
      # directory is mounted); `current` is s6-log's stable name, rotation
      # renames it to @<tai64>.s beside it. s6-log prefixes each line with its
      # own timestamp, which stays in the line.
      fleet.logFiles =
        lib.mapAttrs'
          (name: file: {
            name = "hermes_agent_${name}";
            value = {
              path = "${stateDir}/logs/${file}";
              mountDir = "${stateDir}/logs";
              labels = {
                unit = "podman-hermes-agent.service";
                stack = "hermes-agent";
                host = config.networking.hostName;
                job = "hermes-agent-${name}";
                service_name = "hermes-agent";
              };
            };
          })
          {
            gateway = "gateways/default/current";
            agent = "agent.log";
            errors = "errors.log";
            tool_calls = "tool_calls.log";
          };

      virtualisation.oci-containers.containers.hermes-agent = mkRootlessContainer {
        inherit image;
        cmd = [
          "gateway"
          "run"
        ];

        environment = (appRun "hermes-agent" "hermes-agent").environment // {
          # The image's boot-time config migration rewrites the user layer through
          # a serializer that emits invalid YAML (a bare `{}`) for any section the
          # overlay above pins in full, then restores the file — every start, with
          # a "running on default settings" warning and a .corrupt backup. Nothing
          # 46→51 changes matters with this overlay. Remove at the next image bump
          # and check the log: the skip also skips future migrations.
          HERMES_DASHBOARD_PORT = toString dashboardPort;
          HERMES_DASHBOARD_PUBLIC_URL = "https://${hostname}";
          HERMES_DASHBOARD_OIDC_ISSUER = config.fleet.sso.issuerUrl;
          SEARXNG_URL = "http://${search.run}:${toString search.port}";
          STT_OPENAI_BASE_URL = "${litellmUrl}/v1";
          HERMES_LOCAL_STT_COMMAND = "sh /opt/stt-command.sh {input_path} {output_dir}";
          # Also pinned in the overlay; the environment wins over config, and
          # `hermes` run by exec never goes through the gateway's bridge.
          HERMES_REDACT_SECRETS = "true";
          # Stop gives the gateway its cron drain and s6 its kill step; the
          # grace times sum to --stop-timeout (75 s).
        };
        environmentFiles = lib.optional (builtins.pathExists (
          config.fleet.site.moduleVault + "/hermes-agent/env.sops"
        )) config.sops.secrets."hermes-agent-env".path;

        volumes = [
          "${stateDir}:/opt/data"
          # Single file, not the directory: /etc/hermes also holds the
          # image's provenance record.
          "${managedConfig}:/etc/hermes/config.yaml:ro"
          # The persona. stage2 seeds a default only when the file is missing;
          # the mount makes it the pinned one (read-only, so the agent cannot
          # rewrite its own instructions).
          "${cfg.soul}:/opt/data/SOUL.md:ro"
          "${./assets/stt-command.sh}:/opt/stt-command.sh:ro"
          "${emptyDir}:/opt/data/hooks:ro"
          "${emptyDir}:/opt/data/plugins:ro"
        ];

        # s6-overlay is PID 1 and starts as root, then drops to the hermes
        # user: SETUID/SETGID for that, CHOWN/KILL for its supervision trees,
        # DAC_OVERRIDE/FOWNER for the boot hook's edits of 0600 files, FSETID
        # so chmod 03730 on its supervise dirs keeps the setgid bit. No
        # --user, no --init (s6 reaps), no --read-only (it needs /run and
        # /etc), no podman socket.
        extraOptions = [
          "--cap-drop=ALL"
          "--cap-add=SETUID"
          "--cap-add=SETGID"
          "--cap-add=CHOWN"
          "--cap-add=KILL"
          "--cap-add=DAC_OVERRIDE"
          "--cap-add=FOWNER"
          "--cap-add=FSETID"
          # podman's default is 10 s, shorter than the gateway's cron drain.
          # The unit's TimeoutStopSec (120, the oci-containers default) is above.
          "--stop-timeout=75"
          "--memory=4g"
          "--memory-swap=4g"
          "--pids-limit=1024"
          "--shm-size=1g"
          # Through aardvark, so container names still resolve; keeps the
          # agent off Pi-hole's shared rate limit and the LAN's local records.
          "--dns=1.1.1.1"
          "--sysctl=net.ipv6.conf.all.disable_ipv6=1"
        ];
      };
    })
  ];
}
