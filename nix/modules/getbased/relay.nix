# getbased-relay — the sync relay for getbased, and the context gateway
# beside it (this stack's second file; every file reads the one switch
# declared in getbased.nix).
#
# Upstream: github.com/elkimek/getbased-relay (AGPL-3.0). An Evolu 8 CRDT
# relay: every device keeps the whole profile locally and pushes
# end-to-end-encrypted messages here; the relay stores and forwards
# ciphertext it cannot read. A new browser is pointed at it by the host
# bootstrap (getbased.nix header); by hand it is Settings › Data ›
# Cross-device sync:
#
#   wss://<webApps.getbased-relay.hostname>
#
# ── what it is for, and what it is not ─────────────────────────────────
#
# It makes several browsers one profile, and it keeps that ciphertext on
# this box (snapshotted with the state dataset) instead of upstream's
# server. It is not a backend: nothing here can read, query or chart the
# data. Restoring onto a new device needs the profile's sync mnemonic,
# not this directory — without the mnemonic the relay's copy is noise.
#
# ── the context gateway (Agent Access) ─────────────────────────────────
#
# getbased-context, built from the same source tree (context-gateway/,
# Node built-ins only). When Agent Access is on, the browser encrypts a
# profile's context with the Agent Context key and POSTs it to
# <relay host>/api/context, signed with the owner's sync write key; the
# gateway asks the relay "is this signature the owner's?" over a Unix
# socket in a directory both containers mount (the relay creates it, mode
# 0660, both run as uid 1000) and stores the ciphertext. An MCP client
# (mcp.nix) reads it back with the agent token and decrypts locally. The
# gateway never holds the context key, so it cannot read what it stores.
#
# The socket is authenticated as well, with CONTEXT_VERIFIER_TOKEN: a
# random value minted on this box (getbased-verifier-token below), under
# fleet.machineState — rotated by deleting the file and restarting both
# containers.
#
# CONTEXT_CLIENT_IP_HEADER is deliberately unset. Upstream wants the proxy
# to OVERWRITE it with the peer address, which traefik cannot do without
# a plugin; set but not overwritten, a client could pick its own rate-
# limit bucket. Unset, every request shares traefik's bucket (300/min),
# plenty for one household.
#
# ── ports and routes on the relay's one hostname ───────────────────────
#
#   getbased-relay:4000    the Evolu WebSocket (the webApp below)
#   getbased-relay:4003    /self/* — owner-scoped storage and compaction,
#                          HMAC-signed with the owner's write key
#   getbased-context:4001  /api/* — the context gateway
#   getbased-relay:4002    admin health/metrics, 127.0.0.1 in-container
#
# The app derives /self and /api from the sync URL, so both ride the same
# hostname through raw routers with a path match.
#
# ── no forward auth ────────────────────────────────────────────────────
#
# A browser WebSocket cannot follow the Pocket ID redirect, and the
# session cookie belongs to the app's hostname, not this one. The gate
# would only break sync. What stands in for it: LAN + WireGuard only (no
# exposeRemotely), isolation (traefik the only container that can dial the
# relay or the gateway), payloads encrypted end to end, /self/* and context
# writes signed per owner, context reads behind the agent token, and
# per-owner and global quotas.
#
# What that leaves, by upstream's design: anyone on the LAN or VPN can
# open a sync WebSocket and store data under a new owner of their own, up
# to the 2 GB global quota, after which the real owner's writes are
# refused. Nothing they store can touch or read the owner's data. Watch
# `du` on the relay dir if the LAN ever holds a device you do not trust.
#
# Bumping: the host moves release.relay's version, rev and hash together (nix
# flake prefetch github:elkimek/getbased-relay/<rev>); both images move.

{
  config,
  appFolder,
  appRun,
  lib,
  pkgs,
  mkLocalImage,
  mkRootlessContainer,
  ...
}:

let
  relayVersion = config.fleet.modules.getbased.release.relay.version;
  relayRev = config.fleet.modules.getbased.release.relay.rev;
  relaySrc = pkgs.fetchFromGitHub {
    owner = "elkimek";
    repo = "getbased-relay";
    rev = relayRev;
    inherit (config.fleet.modules.getbased.release.relay) hash;
  };

  stateDir = appFolder "getbased" "relay";
  contextDir = appFolder "getbased" "context";
  # The socket only; both containers mount it at the path below.
  verifierDir = appFolder "getbased" "verifier";
  verifierSocket = "/run/getbased-verifier/verifier.sock";
  verifierEnv = "${config.fleet.machineState}/getbased/verifier.env";
  hostname = config.fleet.webApps.getbased-relay.hostname;

  # Upstream's compose hardening, minus what podman already does.
  hardening = pids: mem: [
    "--init"
    "--read-only"
    "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=64m"
    "--cap-drop=ALL"
    "--pids-limit=${toString pids}"
    "--memory=${mem}"
  ];

  # Upstream's Dockerfile, on the stack's alpine base: better-sqlite3 may
  # compile, so the toolchain is in the build stage only, and the pruned
  # node_modules it leaves behind were built against the same base.
  imageContext = pkgs.runCommand "getbased-relay-image-context" { } ''
    mkdir -p $out
    cp -r ${relaySrc} $out/src
    chmod -R u+w $out/src
    cat > $out/Containerfile <<EOF
    ARG BASE
    FROM \''${BASE} AS build
    RUN apk add --no-cache python3 make g++
    WORKDIR /app
    COPY src/package.json src/package-lock.json ./
    RUN npm ci --no-audit --no-fund
    COPY src/tsconfig.json ./
    COPY src/src/ src/
    RUN npx tsc && npm prune --omit=dev

    FROM \''${BASE}
    WORKDIR /app
    COPY --from=build /app/node_modules node_modules
    COPY --from=build /app/dist dist
    COPY src/package.json ./
    ENV DATA_DIR=/data NODE_ENV=production
    USER node
    EXPOSE 4000 4003
    CMD ["node", "dist/index.js"]
    EOF
  '';

  # The gateway is one file with no dependencies.
  contextImageContext = pkgs.runCommand "getbased-context-image-context" { } ''
    mkdir -p $out
    cp ${relaySrc}/context-gateway/server.js $out/server.js
    cat > $out/Containerfile <<EOF
    ARG BASE
    FROM \''${BASE}
    WORKDIR /app
    COPY server.js .
    ENV CONTEXT_DATA_DIR=/data NODE_ENV=production
    USER node
    EXPOSE 4001
    CMD ["node", "server.js"]
    EOF
  '';

  image = mkLocalImage {
    name = "getbased-relay";
    tagPrefix = relayVersion;
    bases.BASE = config.fleet.images.getbased;
    contextDir = imageContext;
    gates = [ "podman-getbased-relay.service" ];
  };

  contextImage = mkLocalImage {
    name = "getbased-context";
    tagPrefix = relayVersion;
    bases.BASE = config.fleet.images.getbased;
    contextDir = contextImageContext;
    gates = [ "podman-getbased-context.service" ];
  };

  nodePin = {
    upstream = "nodejs/node";
  };
in
{
  config = lib.mkIf config.fleet.modules.getbased.enable {
    fleet.manualPins = lib.mkMerge [
      image.pins
      contextImage.pins
      {
        getbased-relay = nodePin;
        getbased-context = nodePin;
      }
    ];

    # The relay is isolated (iso-getbased-relay-net, traefik the one other
    # peer). The gateway sits only on that bridge, where traefik routes
    # /api/* to it and the MCP server (mcp.nix) reads it without going
    # through traefik. Nothing else on the box can dial either: upstream's
    # relay accepts any WebSocket client, mints owners on first write, and
    # one malformed request line crashes either process (no handler).
    fleet.networkRuns.getbased-context.attachments = [ "iso-getbased-relay" ];

    # Container uid 1000 (`node`) → host 100999. The parent is the operator's.
    # 0700: the relay database holds each owner's write key in the clear,
    # a live credential for that owner's storage and agent tokens.
    fleet.statePaths = {
      ${dirOf stateDir} = { };
      ${stateDir} = {
        uid = 1000;
        mode = "0700";
      };
      ${contextDir} = {
        uid = 1000;
        mode = "0700";
      };
      ${verifierDir} = {
        uid = 1000;
        mode = "0700";
      };
    };

    fleet.webApps.getbased-relay = {
      hostname = lib.mkDefault "health-sync.${config.fleet.baseDomain}";
      serviceName = config.fleet.moduleDefinitions.getbased.native.routes.getbased-relay.run;
      port = config.fleet.moduleDefinitions.getbased.native.routes.getbased-relay.port;
      isolated = true;
      # gatus probes `/` without this, and the WebSocket server never
      # answers a plain GET: the probe would hang into a timeout. The
      # self-service route answers an unsigned request with a 400 (< 500,
      # a pass) and turns into traefik's 502 when the container is gone.
      healthPath = config.fleet.moduleDefinitions.getbased.native.routes.getbased-relay.probe;
    };

    # /self/* and /api/* on the relay's own hostname. Explicit priority so
    # both outrank the webApp's Host() router.
    fleet.httpPaths.getbased-relay-paths = {
      inherit hostname;
      reach = "home";
      routes = {
        getbased-relay-self-rtr = {
          prefixes = [ "/self/" ];
          service = "getbased-relay-self-svc";
          url = "http://getbased-relay:4003";
        };
        getbased-context-rtr = {
          prefixes = [ "/api/" ];
          service = "getbased-context-svc";
          url = "http://getbased-context:4001";
        };
      };
    };

    fleet.logStacks.getbased = [
      "getbased-relay"
      "getbased-context"
    ];

    # The socket's shared secret: minted once, never in the checkout.
    systemd.services.getbased-verifier-token = {
      description = "Mint the getbased relay ↔ context-gateway verifier token";
      before = [
        "podman-getbased-relay.service"
        "podman-getbased-context.service"
      ];
      wantedBy = [
        "podman-getbased-relay.service"
        "podman-getbased-context.service"
        "multi-user.target"
      ];
      after = [ "local-fs.target" ];
      path = [
        pkgs.openssl
        pkgs.coreutils
      ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        set -eu
        install -d -m 0700 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} "${dirOf verifierEnv}"
        if [ ! -s "${verifierEnv}" ]; then
          TOKEN=$(openssl rand -hex 32)
          install -m 0600 -o ${config.fleet.operator.user} -g ${config.fleet.operator.group} /dev/stdin "${verifierEnv}" <<EOF
        CONTEXT_VERIFIER_TOKEN=$TOKEN
        EOF
        fi
      '';
    };

    systemd.services.getbased-relay-image-build = image.service;
    systemd.services.getbased-context-image-build = contextImage.service;

    # The gateway dials the socket the relay makes: start it second.
    systemd.services.podman-getbased-context = {
      after = [ "podman-getbased-relay.service" ];
      wants = [ "podman-getbased-relay.service" ];
    };

    virtualisation.oci-containers.containers = {
      getbased-relay = mkRootlessContainer {
        inherit (image) image;
        environment = (appRun "getbased" "getbased-relay").environment // {
          # 0.0.0.0 inside the container: traefik reaches it over the
          # bridge. Nothing publishes it on the host.
          CONTEXT_VERIFIER_SOCKET = verifierSocket;
          # Upstream's 10 MB per owner is sized for its shared server; one
          # profile with years of labs and wearable summaries can pass it.
          # `info` logs every subscribe with the full owner id, and an owner
          # id is what reads that owner's ciphertext. Warnings (quota and
          # signature refusals) still log.
        };
        environmentFiles = [ verifierEnv ];
        inherit ((appRun "getbased" "getbased-relay")) volumes;
        extraOptions = hardening 128 "1g";
      };

      getbased-context = mkRootlessContainer {
        inherit (contextImage) image;
        environment = (appRun "getbased" "getbased-context").environment // {
          CONTEXT_VERIFIER_SOCKET = verifierSocket;
          # Upstream's compose values: 5 MB per owner, 512 KB per profile,
          # 20 profiles, 3 agent tokens.
          AGENT_CONTEXT_MAX_TOKENS = "3";
        };
        environmentFiles = [ verifierEnv ];
        inherit ((appRun "getbased" "getbased-context")) volumes;
        extraOptions = hardening 64 "256m";
      };
    };
  };
}
