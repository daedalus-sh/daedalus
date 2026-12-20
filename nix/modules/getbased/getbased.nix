# getbased — personal health record, on trial (since 2026-10-02).
#
# Upstream: github.com/elkimek/get-based (AGPL-3.0). Labs (PDF/image
# import with AI extraction and a review step), 197 markers plus custom
# ones, trends, raw 23andMe import, Apple Health file import, therapy and
# medical history. Hosted here to judge it on real data before deciding
# whether to build a fleet app of our own.
#
# ── the data lives in the BROWSER, not on this box ─────────────────────
#
# getbased is a static PWA: every profile sits in that browser's
# IndexedDB/localStorage. This container holds no state and nothing
# under stateRoot backs it up. The only copies are the browser itself and
# the full backups exported from Settings (kept under the health folder
# on the bulk pool). Clearing site data loses everything newer than the last
# backup.
#
# ── what is served, and what is not ────────────────────────────────────
#
# The image builds the pinned rev with upstream's own production build
# (`npm run production:build`: TypeScript, then the static SvelteKit build
# into dist/) and serves dist/ with assets/serve.mjs, unmodified: we carry
# no patch to the source. That build reads git (`rev-parse HEAD`,
# `ls-files`), so the fetched tarball is committed once into a throwaway
# repo first; the commit only labels build-metrics.json. Upstream's
# /api/proxy (wearable OAuth, sun/UV relay), profile-share server and
# Companion (a loopback agent host) are NOT run: the trial needs none, and
# each is a path for data to leave the browser. The sync relay IS run, here,
# by relay.nix.
#
# Upstream's js/analytics-bootstrap loads Umami from a vercel.app host on
# any non-localhost page. It is served as built, and can send nothing: the
# CSP in serve.mjs allows scripts from this origin only, so the browser
# refuses the Umami script before a request leaves. Settings › Privacy turns
# the attempt off as well; that toggle is per browser and does not sync.
#
# ── AI and settings: per browser, carried by sync ──────────────────────
#
# getbased calls the model from the browser, straight to an
# OpenAI-compatible endpoint; LiteLLM answers CORS with `*`. Nothing is
# seeded from this box (until 2026-12-07 a replaced bootstrap file did,
# which meant serving the gateway and Knowledge Base keys to any caller).
# Sync carries the AI, voice and Knowledge Base settings and their keys
# between browsers, so a key is typed once, in the first browser:
#
#   AI      Local AI, OpenAI-compatible, at the gateway with the
#           `getbased` virtual key (the host declares it beside the gateway: smart, stt,
#           tts). When every gateway route is a self-hosted model, lab
#           import's unscrubbed 2000-character preflight never leaves the house.
#   KB      External server, getbased-rag's /query with its key
#           (knowledge.nix)
#
# What sync does NOT carry, so each browser sets it: the relay address
# (wss://<webApps.getbased-relay.hostname>, Settings › Data › Cross-device
# sync › Relay & device options), the analytics toggle, theme and time
# format, and wearable / Apple Health history.
#
# Everything AI needs a provider machine serving the gateway's models; tracking and charts
# do not.
#
# Facts from reading the source at this rev, worth knowing before use:
#   - The gateway gets 60 s to first byte on chat (30 s stream stall; PDF
#     import 180 s). A cold model load on the PC can eat most of that:
#     warm the model, or retry once.
#   - PDF import sends extracted TEXT by default; page images only when
#     text extraction is poor, after a prompt. Upstream recommends ≥14B
#     for lab parsing; Settings › Data › "Test models on lab reports"
#     grades the model we serve.
#   - Apple Health: export.zip is unzipped in memory. Import on a Mac,
#     or upload the bare export.xml. 23andMe: unzip genome_*.zip first.
#
# ── access ─────────────────────────────────────────────────────────────
#
# LAN + WireGuard only (no exposeRemotely), behind Pocket ID forward
# auth. The manifest and icons bypass the gate: the browser fetches a
# manifest without cookies, and iOS fetches touch icons the same way
# (traefik-publishing rule).
#
# Every container of this stack is `isolated` or sits only on an isolated
# app's private bridge: traefik is the one outsider that can dial any of
# them, so no other container on the box reaches the app, the relay, the
# context gateway, the Knowledge Base or its library by name or address.
#
#   iso-getbased-net        getbased                         (+ traefik)
#   iso-getbased-relay-net  getbased-relay, getbased-context,
#                           mcp-getbased                     (+ traefik)
#   iso-getbased-rag-net    getbased-rag, getbased-library,
#                           mcp-getbased                     (+ traefik)
#   getbased-mcp-net        mcp-getbased, litellm            (mcp.nix)
#
# ── what the page may reach ────────────────────────────────────────────
#
# serve.mjs's CSP lists every origin the browser may connect to: this one,
# the gateway, the relay (https for /self and /api, wss for sync) and the
# Knowledge Base — CONNECT_ORIGINS below, and nothing else. Upstream's
# policy allows any https: host. With ours a cloud AI provider, the
# in-browser model fetches (Hugging Face, jsDelivr), Open-Meteo for the
# Light page, wearable clouds and nostr all fail in the browser before a
# byte leaves; widening it is an edit here, deliberately.
#
# Bumping: the host moves release.app's version, rev and hash together (nix flake prefetch
# github:elkimek/get-based/<rev>); the context hash moves the tag, and
# the next rebuild builds and restarts it.

#
# The host brings:
#   fleet.modules.getbased.enable          the switch (default off, as every catalog module)
#   fleet.modules.getbased.release         app, agents and relay: the three upstream commits
#   fleet.modules.getbased.exposeRemotely  optional: its MCP connector off the LAN too
#   fleet.services.gatewayClients.getbased the browser's gateway key (its models)
#   fleet.images.{getbased,getbased-kb}    the node and python bases
#   site/vault/modules/getbased/mcp-env.sops   optional: the MCP server's token and context key
{
  config,
  lib,
  pkgs,
  mkLocalImage,
  mkRootlessContainer,
  ...
}:

let
  inherit (config.fleet.modules.getbased.release.app) version rev;
  src = pkgs.fetchFromGitHub {
    owner = "elkimek";
    repo = "get-based";
    inherit rev;
    inherit (config.fleet.modules.getbased.release.app) hash;
  };

  nodeImage = config.fleet.images.getbased;

  # Two stages on one base: the build keeps the checkout, node_modules and
  # git (header: "what is served"); the runtime gets dist/ and serve.mjs,
  # as `node`.
  imageContext = pkgs.runCommand "getbased-image-context" { } ''
    mkdir -p $out
    cp -r ${src} $out/src
    chmod -R u+w $out/src
    cp ${./assets/serve.mjs} $out/serve.mjs
    cat > $out/Containerfile <<EOF
    ARG BASE
    FROM \''${BASE} AS build
    RUN apk add --no-cache git
    WORKDIR /src
    COPY src/ ./
    ENV PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1
    RUN git init -q \
     && git add -A \
     && git -c user.name=getbased -c user.email=getbased@localhost \
          commit -q -m "elkimek/get-based ${rev}" \
     && npm ci --no-audit --no-fund \
     && npm run production:build

    FROM \''${BASE}
    COPY --from=build /src/dist /srv/getbased
    COPY serve.mjs /srv/serve.mjs
    USER node
    EXPOSE 8080
    CMD ["node", "/srv/serve.mjs"]
    EOF
  '';

  image = mkLocalImage {
    name = "getbased";
    tagPrefix = version;
    bases.BASE = nodeImage;
    contextDir = imageContext;
    gates = [ "podman-getbased.service" ];
  };
in
{
  options.fleet.modules.getbased.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "getbased — personal health record (trial).";
  };
  options.fleet.modules.getbased.exposeRemotely = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = "Offer its MCP connector through the gateway off the LAN as well (fleet.services.connectors).";
  };
  options.fleet.modules.getbased.release =
    let
      str =
        description: example:
        lib.mkOption {
          type = lib.types.str;
          inherit description example;
        };
      sri =
        what:
        str "SRI hash of ${what}'s source tree." "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    in
    {
      app = {
        version = str "The tag prefix of the app's image: a release (`v1.27.0`) or `main-<short rev>`." "v1.27.0";
        rev = str "The elkimek/get-based commit the app is built from." "8341efb…";
        hash = sri "that commit";
      };
      agents = {
        rev = str "The elkimek/getbased-agents commit the knowledge base, its dashboard and the MCP server are built from." "590b531…";
        hash = sri "that commit";
        rag = str "packages/rag's version at that commit." "0.8.1";
        dashboard = str "packages/dashboard's version at that commit." "0.7.1";
        mcp = str "packages/mcp's version at that commit." "0.3.1";
      };
      relay = {
        version = str "The elkimek/getbased-relay release." "2.0.1";
        rev = str "That release's commit." "6788f88…";
        hash = sri "that commit";
      };
    };
  config = lib.mkIf config.fleet.modules.getbased.enable {
    fleet.manualPins = lib.mkMerge [
      image.pins
      {
        getbased = {
          upstream = "nodejs/node";
        };
      }
    ];

    # What the Health › Record tab says each piece is built from: locally
    # built tags are not versions the dashboard can parse.
    fleet.dashboard.getbased.env =
      let
        agents = import ./agents-source.nix pkgs config.fleet.modules.getbased.release.agents;
      in
      {
        GETBASED_REV = rev;
        # The agent tools (knowledge.nix, mcp.nix): one commit, three packages.
        GETBASED_AGENTS_REV = agents.src.rev;
        GETBASED_RAG_VERSION = agents.versions.rag;
        GETBASED_DASHBOARD_VERSION = agents.versions.dashboard;
        GETBASED_MCP_VERSION = agents.versions.mcp;
      };

    # The header's "access": traefik is the only peer of every container here.
    fleet.bridgeSubnets = {
      iso-getbased = config.fleet.allocations.subnet "iso-getbased" "10.89.32.0/24";
      iso-getbased-relay = config.fleet.allocations.subnet "iso-getbased-relay" "10.89.33.0/24";
      iso-getbased-rag = config.fleet.allocations.subnet "iso-getbased-rag" "10.89.34.0/24";
    };

    fleet.webApps.getbased = {
      hostname = lib.mkDefault "health.${config.fleet.baseDomain}";
      serviceName = config.fleet.moduleDefinitions.getbased.native.routes.getbased.run;
      port = config.fleet.moduleDefinitions.getbased.native.routes.getbased.port;
      auth = "oidc";
      isolated = true;
      healthPath = config.fleet.moduleDefinitions.getbased.native.routes.getbased.probe;
      authBypassRule = "Path(`/manifest.json`) || Path(`/icon.svg`) || Path(`/icon-192.png`) || Path(`/icon-512.png`)";
    };
    fleet.ssoClients.getbased = {
      displayName = "Getbased Health Record";
      description = "Personal health record: labs, genome, body";
    };

    fleet.logStacks.getbased = [ "getbased" ];

    systemd.services.getbased-image-build = image.service;

    virtualisation.oci-containers.containers.getbased =
      let
        gateway = "https://${config.fleet.webApps.litellm.hostname}";
        relay = config.fleet.webApps.getbased-relay.hostname;
        kb = "https://${config.fleet.webApps.getbased-rag.hostname}";
      in
      mkRootlessContainer {
        inherit (image) image;
        # Static files only, as the image's `node`, with no secret and no
        # mount: everything the page may connect to besides itself.
        environment.CONNECT_ORIGINS = "${gateway} https://${relay} wss://${relay} ${kb}";
        extraOptions = [
          "--read-only"
          "--cap-drop=ALL"
        ];
      };
  };
}
