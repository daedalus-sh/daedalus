# The controller — the daedalus agent (agent/) on the box itself, in
# with every job of the home (`holds`): one process as the operator. It serves the browser
# (through the ingress adapter, `daedalus-edge`), its local socket, the box's
# facts at the `minimal` telemetry level, the metrics page every machine's
# telemetry is scraped from, the listener the other machines' links reach,
# the box's Claude remote control in the configuration checkout, and the
# Claude sessions a page asks it to resume.
#
# agent/README.md "The computer that keeps the home" is what the agent does with each of
# these; nix/README.md "The controller" is how this box wires them — ports
# and firewall, the advertised address, config.toml, the unit's environment
# and sandbox. The root helper is root-helper.nix, Claude's logs
# claude-logs.nix; the session host the controller writes the allow-list of
# is session-host.nix.
{
  config,
  lib,
  pkgs,
  mkRootlessContainer,
  mkSecretRender,
  hostUid,
  ...
}:

let
  names = import ../../lib/names.nix;
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    controllerDir
    controllerDataDir
    claudeUnit
    imageDir
    rootSocket
    mkAgent
    haveGithubApp
    directHook
    hooksHost
    hookBinding
    githubAppField
    githubTokenDir
    runnerJitDir
    verbsDir
    ;

  # The adapter cannot inherit any controller or root code. Keep its
  # closure independent of the platform agent.
  inherit (config.fleet.daedalus) metricInputs viewer;
  # The inputs the controller fills: every one an enabled
  # module provides. One that reads a version from metrics
  # and its release gap from the feed is wired that way only where its metrics
  # upstream runs: without it there is no version to compare, and wiring it
  # would start the feed reader for nothing.
  selectedMetrics = builtins.filter (input: sourceOf input != "metrics+feed" || reachable input) (
    builtins.attrNames metricInputs
  );
  # What each input reads through (agent/controller-core/catalog/
  # input-sources.json; an input it does not name reads the metrics reader):
  # `metrics`, `feed`, `metrics+feed`, `local` (a file the controller
  # reads itself) or `host` (the host reader, below). The socket an input is given is the one it
  # reads, so a feed-only input needs no monitoring.
  inputSources = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/input-sources.json
  );
  sourceOf = input: inputSources.${input} or "metrics";
  readsMetrics =
    input:
    builtins.elem (sourceOf input) [
      "metrics"
      "metrics+feed"
      "metrics+services"
    ];
  inputSocket =
    input:
    let
      source = sourceOf input;
    in
    if source == "local" then
      "local"
    else if source == "feed" then
      "${feedsDir}/feed.sock"
    else if source == "host" then
      (if hostReachable input then "${hostDir}/host.sock" else "disabled")
    else if source == "modules" || source == "modules+feed" then
      config.fleet.daedalus.modulesSockets.${input} or "disabled"
    else if readsCloudflare input then
      (if cloudflareReachable input then "${cloudflareDir}/cloudflare.sock" else "disabled")
    else if readsServices input && !(readsMetrics input) then
      (if servicesReachable input then "${servicesDir}/services.sock" else "disabled")
    else if reachable input then
      metricsDir + "/metrics.sock"
    else
      "disabled";
  # What the metrics reader dials for an input: Traefik's API for the proxy's
  # own reads, Loki for a `.loki` input, Prometheus for the rest. An input
  # whose upstream this host does not run is disabled, never given a socket.
  readsTraefik =
    input:
    builtins.elem input [
      "network.dns.served"
      "network.general.routers"
      "network.proxy.routes"
      "network.proxy.traefik"
    ];
  reachable =
    input:
    readsMetrics input
    && (!(readsServices input) || servicesReachable input)
    && (
      if readsTraefik input then
        config.fleet.modules.traefik.enable
      else
        config.fleet.modules.monitoring.enable
        && (!(lib.hasSuffix ".loki" input) || config.fleet.modules.logging.enable)
    );
  metricsReader = lib.any reachable selectedMetrics;
  # The host reader (agent/edge/src/host.rs): Pi-hole's FTL on the host's
  # loopback and the router's onboarding page, from the host's own network
  # namespace, where both are. A unit, not a container: a container in the
  # host netns would be the same reach with more machinery. It runs as a
  # dynamic user, and its firewall admits 127.0.0.1 and the gateway alone;
  # the controller trusts the owner of its socket's directory, which systemd
  # creates for this unit. Pi-hole's reads are there only with Pi-hole, the
  # router's only with a gateway bound.
  hostDir = "/run/daedalus-host-ipc";
  hostReachable =
    input:
    if input == "network.general.router" then
      config.fleet.gateway != ""
    else
      config.fleet.modules.pihole.enable;
  hostReader = lib.any (input: sourceOf input == "host" && hostReachable input) selectedMetrics;
  # The services reader (agent/edge/src/services.rs): healthchecks and
  # Grafana, each read with its own key on an internal bridge the services
  # it reads share with it alone. Each input names the service it reads (a
  # module and its container); an input whose service this host does not
  # run is disabled, and a service no active input reads does not join, so
  # never recreates. The keys are rendered below, one file each, readable by
  # the reader's uid alone.
  servicesDir = "/run/daedalus-services-ipc";
  servicesBinding = "/run/daedalus-services-binding";
  servicesUser = adapter "services";
  servicesOf = {
    "monitoring.jobs.checks" = {
      module = "healthchecks";
      container = "healthchecks";
    };
    "monitoring.alerts.grafana" = {
      module = "monitoring";
      container = "grafana";
    };
    # Communications › Relay: Grafana's mail contact points.
    "communications.relay.grafana" = {
      module = "monitoring";
      container = "grafana";
    };
    # The routing table's Pocket ID clients (with Traefik's routers, through
    # the metrics reader).
    "network.proxy.routes" = {
      module = "pocket-id";
      container = "pocket-id";
    };
    # Home › Sign-in: Pocket ID's clients, accounts, groups, settings and
    # audit log (inputs/signin.rs).
    "home.signin.idp" = {
      module = "pocket-id";
      container = "pocket-id";
    };
  };
  # Where each service's key comes from: the dashboard's service keys, or
  # Pocket ID's own env (its STATIC_API_KEY stays in that stack's secret).
  serviceKeyStore = {
    healthchecks = "daedalus-service-keys";
    grafana = "daedalus-service-keys";
    pocket-id = "pocket-id-env";
  };
  # The bridge each service is read on. healthchecks is isolated (it signs
  # in whoever X-Forwarded-Email names), so it shares no bridge with another
  # service: a pinned pair bridge of its own with the reader, guarded with
  # its private subnet (platform/isolation.nix, `isolatedReaders`).
  servicesBridge =
    container: if container == "healthchecks" then "daedalus-services-hc" else "daedalus-services";
  servicesBridges = lib.unique (map servicesBridge servicesRead);
  readsServices =
    input:
    builtins.elem (sourceOf input) [
      "services"
      "services+feed"
      "metrics+services"
    ];
  servicesReachable =
    input:
    readsServices input
    && (
      if builtins.elem input exitInputs then
        exitNames != [ ]
      else if input == "network.intercept.state" then
        interceptReader != null
      else
        servicesOf ? ${input}
        && config.fleet.modules.${servicesOf.${input}.module}.enable
        && (config.sops.secrets ? ${serviceKeyStore.${servicesOf.${input}.container}})
    );
  servicesRead = lib.unique (
    map (input: servicesOf.${input}.container) (
      lib.filter (input: servicesReachable input && servicesOf ? ${input}) selectedMetrics
    )
  );
  # The VPN exits whose control servers the services reader reads (each on
  # its `<exit>-control` link, at the ledger's `controllerReader` address;
  # platform/lib/exit-links.nix admits it there), in the order both ends
  # number them.
  exitNames =
    let
      names = lib.sort builtins.lessThan (
        lib.attrNames (lib.filterAttrs (_: e: e.bridged or false) config.fleet.vpnEgress)
      );
    in
    # daedalus_queries::services::EXITS
    assert lib.assertMsg (lib.length names <= 4) "the services reader reads at most four VPN exits";
    names;
  # The inputs that read the exits' control servers (daily/inputs/exits.rs).
  exitInputs = [
    "network.outbound.exits"
    "media.downloaders.vpn"
  ];
  readsExits = lib.any (i: builtins.elem i selectedMetrics) exitInputs && exitNames != [ ];
  exitLinks = map (
    e: "${e}-control:ip=${config.fleet.allocations.peer "${e}-control" "controllerReader"}"
  ) exitNames;
  # The intercept addon's state API, where the host says it is: a pair
  # bridge with the proxy, its name there and the port.
  interceptReader = config.fleet.daedalus.interceptReader;
  readsIntercept = builtins.elem "network.intercept.state" selectedMetrics && interceptReader != null;
  bridgeMembers =
    bridge:
    lib.sort builtins.lessThan (
      lib.attrNames (
        lib.filterAttrs (
          _: run: builtins.elem bridge (map (a: lib.head (lib.splitString ":" a)) (run.attachments or [ ]))
        ) config.fleet.networkPlan
      )
    );
  servicesReader = servicesRead != [ ] || readsExits || readsIntercept;
  # The Cloudflare reader (agent/edge/src/cloudflare.rs): the zone, its
  # records and DNSSEC, and the tunnel and its ingress rules, from
  # api.cloudflare.com with the box's one Cloudflare token. That token can
  # edit the whole zone, so this reader is sealed: a container of its own
  # with its own uid, the token its one bound file and nothing else of the
  # box mounted, never beside the feed parser. The paths are fixed in code
  # and built from the ids bound here. The tunnel's reads need cloudflared,
  # whose ids Settings shows.
  cloudflareDir = "/run/daedalus-cloudflare-ipc";
  cloudflareBinding = "/run/daedalus-cloudflare-binding";
  cloudflareUser = adapter "cloudflare";
  cf = config.fleet.cloudflare;
  # Settings › Box (`settings.box_settings`, agent/src/service/web/deploy/
  # site_state/box_settings.rs): the box's facts as DAEDALUS_SETTINGS_<name>.
  # Blank ones are left out: the controller reads a blank value as unset.
  settingsFacts =
    let
      dashboardEnv = lib.foldl' (all: d: all // d.env) { } (lib.attrValues config.fleet.dashboard);
    in
    lib.filterAttrs (_: v: v != "") {
      PUBLIC_URL = "https://${currentWeb.hostname}";
      DDNS_HOST = lib.head (config.services.ddclient.domains ++ [ "" ]);
      DDNS_INTERVAL = config.services.ddclient.interval;
      CF_ZONE_ID = cf.zoneId;
      CF_ACCOUNT_ID = dashboardEnv.CF_ACCOUNT_ID or "";
      CF_TUNNEL_ID = dashboardEnv.CF_TUNNEL_ID or "";
    };
  readsCloudflare =
    input:
    builtins.elem (sourceOf input) [
      "cloudflare"
      "cloudflare+feed"
    ];
  readsTunnel =
    input: lib.hasPrefix "network.general." input || lib.hasPrefix "network.wireguard." input;
  cloudflareReachable =
    input:
    readsCloudflare input
    && (
      if readsTunnel input then
        (config.fleet.modules.cloudflared.enable or false) && cf.accountId != "" && cf.tunnelId != ""
      else
        cf.zoneId != ""
    );
  # Settings › Accounts and the Cloudflare token door ask the reader too
  # (6.5.6): its token verify, zone and tunnel reads, and the candidate
  # check, which verifies a pasted token and lists, creates and deletes one
  # TXT record with it (agent/queries/src/cloudflare/candidate.rs).
  cloudflareOps = cf.zoneId != "";
  cloudflareReader = lib.any cloudflareReachable selectedMetrics || cloudflareOps;
  # The run reader (agent/edge/src/runners.rs), for the controller's runner
  # pass while Rust owns the machines (wave 6.3.4): what started a workflow
  # run, the one GET it may send, with the installation token of the run's
  # account. The tokens are the ones the github-token verb already mints;
  # daedalus-runners-tokens projects them (account and token, nothing else)
  # for this reader's uid alone, since the verb's own files are the
  # operator's. Its own container, nothing else of the box mounted.
  runnersReader = haveGithubApp;
  runnersDir = "/run/daedalus-runners-ipc";
  runnersBinding = "/run/daedalus-runners-binding";
  runnersUser = adapter "runners";
  # The deploy reader (agent/edge/src/deploy.rs), for the controller's deploy
  # pages (wave 6.8.2): GitHub with read-only grants of its own, one per
  # installation, Vercel with the box's token, the registry anonymously and
  # the apps' icon paths. Its switch and credentials are deploy-reader.nix's;
  # its own container, nothing else of the box mounted.
  deployReader = config.fleet.daedalus.deployReader.enable;
  deployReporter = config.fleet.daedalus.deployReporter.enable;
  reportDir = "/run/daedalus-report-ipc";
  reportUser = adapter "reporter";
  hookUser = adapter "webhook";
  hookDir = "/run/daedalus-webhook-ipc";
  deployDir = "/run/daedalus-deploy-ipc";
  deployBinding = "/run/daedalus-deploy-binding";
  deployUser = adapter "deploy";
  # The sources reader (agent/edge/src/sources.rs), for AI › Outside the
  # house: asks a service or an address which models it has, with the key just
  # pasted. It holds no key and nothing of the box is mounted; its one way is
  # out, and to an address in the house when one is given.
  sourcesReader = config.fleet.daedalus.gatewayUrl != null;
  sourcesDir = "/run/daedalus-sources-ipc";
  sourcesUser = adapter "sources";
  # The gateway's way to the controller for a model name given to computers
  # (agent/edge/src/models.rs): the gateway asks this container, on a bridge
  # only the two are on, and the controller picks the computer that answers.
  modelsDoor = sourcesReader && config.fleet.modules.litellm.enable;
  modelsDir = "/run/daedalus-models-ipc";
  modelsUser = adapter "models";
  readsService = container: builtins.elem container servicesRead;
  serviceKeys = config.sops.secrets.daedalus-service-keys.path;
  # One key file for the reader: rendered as its uid, 0400, never the operator's.
  serviceKey =
    name: description: prep: content:
    mkSecretRender {
      inherit description prep content;
      gates = [ "podman-daedalus-services.service" ];
      dir = servicesBinding;
      file = "${servicesBinding}/${name}";
      owner = servicesUser.host;
      group = servicesUser.host;
    };
  traefikReader = lib.any (input: readsTraefik input && reachable input) selectedMetrics;
  promReader = lib.any (input: !(readsTraefik input) && reachable input) selectedMetrics;
  viewerEnabled = reachable "viewer.loki" && builtins.elem "viewer.loki" selectedMetrics;
  # Both ends check the same applied inventory. Private bridge streams
  # retain their existing Grafana path during the viewer transition.
  viewerSources =
    let
      containers = builtins.attrNames config.virtualisation.oci-containers.containers;
      containerUnits = map (name: "podman-" + name) containers;
      # The operating system's own that the module system never names; the
      # rest of them are the `systemd-` family.
      osUnits = [
        "emergency"
        "fstrim"
        "rescue"
      ];
      visible = name: !(lib.any (prefix: lib.hasPrefix prefix name) viewer.privatePrefixes);
      stacks = lib.filterAttrs (
        name: members: visible name && members != [ ] && lib.all visible members
      ) config.fleet.logStacks;
      # Every unit the generation defines, the operator's own too. A container's
      # unit is the container's own entry above, and a private one's holds the
      # very lines `privatePrefixes` keeps out, so neither is listed here.
      # `user@` gathers every container anybody runs by hand, private or not.
      # Sorted by unit file name, whichever module named them.
      units = lib.sort (a: b: a + ".service" < b + ".service") (
        builtins.filter
          (
            name:
            visible name
            && !(builtins.elem name containerUnits)
            && !(lib.hasPrefix "podman-" name && !visible (lib.removePrefix "podman-" name))
            && name != "user@"
          )
          (
            lib.unique (
              builtins.attrNames config.systemd.services
              ++ builtins.attrNames config.systemd.user.services
              ++ osUnits
            )
          )
      );
    in
    builtins.toJSON (
      map (container: { inherit container; }) (builtins.filter visible containers)
      ++ map (stack: { inherit stack; }) (
        builtins.attrNames stacks ++ lib.sort lib.lessThan (lib.unique ([ "kernel" ] ++ viewer.stacks))
      )
      ++ map (name: { unit = name + ".service"; }) units
      ++ [ { unit = "init.scope"; } ]
      ++ lib.optional (config.systemd.services ? "notify-email@") { units = "notify-email@.+"; }
      ++ [
        { units = "systemd-.+\\.service"; }
        { unit = "claude-session"; }
      ]
      ++ map (pattern: { units = pattern; }) viewer.unitPatterns
      ++ map (job: { inherit job; }) viewer.jobs
    );
  # Each adapter container runs as a user of its own (`adapterUids`), never
  # as container root, which is the owner of every app: what an escape from one
  # reaches is its own sockets and files. `uid` is the container's id, `host`
  # the uid the controller's peer checks see and the files are owned by.
  adapter = name: rec {
    uid = config.fleet.daedalus.adapterUids.${name};
    host = hostUid uid;
    user = "${toString uid}:${toString uid}";
  };
  edgeUser = adapter "edge";
  metricsUser = adapter "metrics";
  # A socket an adapter serves lives in a directory of its own, outside the
  # unit's RuntimeDirectory (which holds only podman's ctr-id): owned by the
  # operator, who dials it, and writable by the adapter's group alone.
  serverDir = user: dir: "d ${dir} 0770 ${config.fleet.operator.user} ${toString user.host} -";
  # A socket the controller serves for the edge: the edge's group may only
  # traverse the directory, and the controller's peer check is the gate.
  clientDir = clientDirOf edgeUser;
  clientDirOf = user: dir: "d ${dir} 0710 ${config.fleet.operator.user} ${toString user.host} -";
  metricsDir = "/run/daedalus-metrics-ipc";
  feedsUser = adapter "feeds";
  # The live feed reader (agent/edge/src/feed/live.rs), for the Updates pages,
  # the tabs' release feeds and the MCP reads the controller serves. Its own
  # container: the only edge role with a route out, and nothing of the box in it.
  feedsDir = "/run/daedalus-feeds-ipc";
  moduleReleases = pkgs.writeText "module-releases.json" (
    builtins.toJSON (config.fleet.export.domains.updates.data.releases or { })
  );
  # The reader's GitHub grant (host/feeds-grant.sh): read-only, one public
  # repository, its own directory, mounted into daedalus-feeds alone. Only
  # where the App's key is on the box; elsewhere the reader is anonymous.
  feedGrant = haveGithubApp;
  feedGrantDir = "/run/daedalus-feeds-grant";
  feedGrantScript = mkAgent {
    name = "daedalus-feeds-grant";
    runtimeInputs = [
      pkgs.openssl
      pkgs.curl
      pkgs.jq
      pkgs.coreutils
      pkgs.gnused # gh_redact
    ];
    vars = {
      PEM = config.sops.secrets."github-app-pem".path;
      CLIENT_ID = githubAppField "clientId";
      OWNER = githubAppField "owner";
      OWNER_ID = config.fleet.github.expectedOwnerId;
      OUT_DIR = feedGrantDir;
      READER_UID = feedsUser.host;
    };
    files = [
      ./host/github-lib.sh
      ./host/feeds-grant.sh
    ];
  };
  edgeContainers = [
    "daedalus-edge"
  ]
  ++ lib.optional metricsReader "daedalus-metrics"
  ++ [ "daedalus-feeds" ]
  ++ lib.optional servicesReader "daedalus-services"
  ++ lib.optional cloudflareReader "daedalus-cloudflare"
  ++ lib.optional runnersReader "daedalus-runners"
  ++ lib.optional deployReader "daedalus-deploy-reader"
  ++ lib.optional sourcesReader "daedalus-sources"
  ++ lib.optional modelsDoor "daedalus-models"
  ++ lib.optional deployReporter "daedalus-deploy-reporter"
  ++ lib.optional directHook "daedalus-webhook";
  currentWeb = config.fleet.webApps.daedalus;
  edgeAddress = config.fleet.networkPlan.traefik.peers.http-daedalus-compare.address;
  webDir = "/run/daedalus-web";
  # The browser bundle the controller serves, with the module pages the
  # app's image has: a page missing here is a tab that throws in the browser.
  assets = import ../../pkgs/controller-assets.nix {
    inherit pkgs;
    root = ../../..;
    pages = import ./module-pages.nix { inherit lib config; };
  };
  # The module pages by module, as file names (`tab.read`'s inventory).
  modulePagesFile = pkgs.writeText "module-pages.json" (
    builtins.toJSON (
      lib.mapAttrs (_: dir: builtins.attrNames (builtins.readDir dir)) (
        import ./module-pages.nix { inherit lib config; }
      )
    )
  );
  # The stacks' dashboard env (fleet.dashboard.<id>.env), merged.
  boardEnv = lib.foldl' (all: d: all // d.env) { } (lib.attrValues config.fleet.dashboard);
  # No page frames another service: the Grafana log frame went in 6.0.5.
  csp = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; font-src 'self' data:; connect-src 'self'; frame-src 'self'; frame-ancestors 'none'; form-action 'self' https://github.com; base-uri 'self'; object-src 'none'";
  edgeDir = "/run/daedalus-edge-ipc";
  storeDir = "${config.fleet.machineState}/controller";
  edge = pkgs.rustPlatform.buildRustPackage {
    pname = "daedalus-edge";
    version = (builtins.fromTOML (builtins.readFile ../../../agent/edge/Cargo.toml)).package.version;
    sourceRoot = "source/agent";
    src = lib.fileset.toSource {
      root = ../../..;
      fileset = lib.fileset.unions (
        import ../../pkgs/workspace-manifests.nix
        ++ [
          (lib.fileset.fileFilter (file: file.name == "feeds.json") ../../../ui/src)
          # The queries tests check every catalog manifest's declared reads.
          (lib.fileset.fileFilter (file: file.name == "module.json") ../../../nix/modules)
          ../../../agent/edge
          ../../../agent/edge-protocol
          ../../../agent/queries
          ../../../agent/redact
          ../../../agent/tools
          # The webhook tests read the fixtures they share with the deploy crate.
          ../../../agent/deploy/fixtures/delivery.json
          ../../../agent/deploy/fixtures/exchanges.json
          # The integrations' public datasets, and the recorded ones their tests read.
          (lib.fileset.fileFilter (file: file.name == "datasets.rs") ../../../nix/modules)
          (lib.fileset.fileFilter (file: file.name == "reads.json") ../../../nix/modules)
        ]
      );
    };
    cargoBuildFlags = [
      "-p"
      "daedalus-edge"
    ];
    cargoTestFlags = [
      "-p"
      "daedalus-edge"
      "-p"
      "daedalus-edge-protocol"
      "-p"
      "daedalus-queries"
    ];
    cargoLock.lockFile = ../../../agent/Cargo.lock;
    meta.mainProgram = "daedalus-edge";
  };
  edgeImage = pkgs.dockerTools.streamLayeredImage {
    name = "localhost/daedalus-edge";
    config = {
      Entrypoint = [ (lib.getExe edge) ];
      Labels."org.opencontainers.image.version" = edge.version;
      Labels."org.opencontainers.image.source" = "https://github.com/${names.repo}";
    };
  };

  # The container init forwards SIGTERM. Running the relay itself as PID 1
  # otherwise delays every switch until Podman escalates to SIGKILL.
  edgeOptions = check: [
    "--init"
    "--cap-drop=ALL"
    "--read-only"
    "--read-only-tmpfs=false"
    "--health-cmd=${
      builtins.toJSON [
        (lib.getExe edge)
        check
      ]
    }"
    "--health-interval=30s"
    "--health-timeout=5s"
  ];
  sessionHost = config.fleet.daedalus.sessionHost;

  agent = pkgs.callPackage ../../pkgs/daedalus-agent.nix { };
  inherit (import ../../platform/lib/hardening-lib.nix) hardening;

  # Its state (state.json, identity.key, a rotation's files), its local socket
  # (run/) and logs: the one place the service writes besides its API
  # socket's directory. The session host (session-host.nix, the same uid)
  # reads one file of it: the allow-list the controller keeps there.
  dataDir = controllerDataDir;

  # Where the agent reads config.toml: its Linux default directory.
  configDir = "/var/lib/daedalus-agent";

  port = config.fleet.daedalus.controllerPort;
  # Written into config.toml so the agent and the scrape below agree.
  inherit (config.fleet.daedalus) statusPort;

  # Without a domain nobody else can look its name up.
  calledAt = if config.fleet.noDomain then config.fleet.lanIp else config.fleet.wanHost;
  configFile = (pkgs.formats.toml { }).generate "daedalus-agent-controller.toml" {
    holds = [
      "settings"
      "sign-in"
      "database"
      "door"
      "builds"
    ];
    updates = "nix";
    data_dir = dataDir;
    # The box already has node-exporter and its own snapshots; minimal is the
    # machine and how it is doing, no drives, services or package lists.
    telemetry = "minimal";
    controller = {
      claude_remote_control = true;
      claude_workdir = config.fleet.config.repo;
      claude_unit = claudeUnit;
      root_socket = rootSocket;
      listen = "0.0.0.0:${toString port}";
      # The metrics page, on the LAN address alone: what the Prometheus
      # container's connections arrive at (pasta's host alias), and the
      # upgrade guard's checks dial.
      metrics_listen = "${config.fleet.lanIp}:${toString statusPort}";
      advertise = [ "${calledAt}:${toString port}" ];
    }
    // {
      # The update family in the store (updates-plan.nix): `updates.*`, and
      # the update verbs admitted there; their status files are read here.
      updates.verbs_dir = verbsDir;
    }
    // lib.optionalAttrs sessionHost.enable {
      # The session host (session-host.nix).
      session_host = {
        address = "${calledAt}:${toString sessionHost.port}";
        allow_list = sessionHost.allowList;
        status_file = sessionHost.statusFile;
        config = sessionHost.configFile;
        inherit (sessionHost) bin;
      };
    }
    # The apps opened through the home's own front (platform/front/).
    // lib.optionalAttrs (config.fleet.front.apps != { }) {
      front = lib.mapAttrsToList (id: port: {
        inherit id;
        inherit (config.fleet.plans.${config.networking.hostName}.apps.${id}) name;
        at = "127.0.0.1:${toString port}";
      }) config.fleet.front.apps;
    };
  };
in
{
  imports = [ ./deploy-reporter.nix ];
  options.fleet.daedalus.interceptReader = lib.mkOption {
    type = lib.types.nullOr (
      lib.types.submodule {
        options = {
          bridge = lib.mkOption {
            type = lib.types.str;
            description = "A bridge the host attaches the proxy to for this read alone; the reader joins it, as an internal bridge.";
          };
          host = lib.mkOption {
            type = lib.types.str;
            description = "The proxy's container name on that bridge.";
          };
          port = lib.mkOption {
            type = lib.types.port;
            description = "The addon API's port.";
          };
        };
      }
    );
    default = null;
    description = ''
      Where the intercept addon's state API is read for Network › Intercept
      (`network.intercept.state`). The services reader joins the bridge and
      sends `GET /api/state` there, with no credential; the bridge must hold
      the reader and the proxy alone.
    '';
  };
  options.fleet.daedalus.statusPort = lib.mkOption {
    type = lib.types.port;
    default = 7787;
    description = ''
      The TCP port of the controller's metrics page (`/healthz`,
      `/nodes/metrics`): bound on `fleet.lanIp` alone, opened on none, and
      scraped by the `nodes` job through the containers' host alias, whose
      connections arrive at that address.
    '';
  };

  options.fleet.daedalus.metricInputs = lib.mkOption {
    type = lib.types.attrsOf (lib.types.strMatching "[A-Z][A-Z0-9_]*");
    default = { };
    description = ''
      The inputs the metrics reader can serve: input name -> the tag of the
      `DAEDALUS_<TAG>_SOCKET` variable the controller reads it through. The
      control plane names its own; every other stack names the inputs about
      itself, inside its own switch.
    '';
    example = {
      "media.library.metrics" = "LIBRARY_METRICS";
    };
  };
  options.fleet.daedalus.viewer = {
    privatePrefixes = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = ''
        Container and log-stack name prefixes the log viewer never lists: a
        stack whose logs hold private content names its own.
      '';
      example = [ "chat" ];
    };
    stacks = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Log `stack` labels the viewer lists beside `fleet.logStacks` (`kernel` always).";
    };
    unitPatterns = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Unit-name regular expressions the viewer lists, for a module's family of units.";
    };
    jobs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Log `job` labels the viewer lists, in order.";
    };
  };
  options.fleet.daedalus.adapterUids =
    lib.genAttrs
      [
        "edge"
        "metrics"
        "feeds"
        "services"
        "cloudflare"
        "runners"
        "deploy"
        "vpn"
        "reporter"
        "webhook"
        "sources"
        "models"
      ]
      (
        name:
        lib.mkOption {
          type = lib.types.ints.between 1 65535;
          default =
            {
              edge = 64001;
              metrics = 64002;
              feeds = 64004;
              services = 64005;
              cloudflare = 64006;
              runners = 64008;
              deploy = 64009;
              vpn = 64011;
              reporter = 64012;
              webhook = 64013;
              sources = 64014;
              models = 64015;
            }
            .${name};
          description = ''
            The container uid the `daedalus-${name}` adapter runs as, mapped
            into the operator's subordinate range (`hostUid`). Never 0, which
            is the operator, and none another container runs as: the
            controller's peer checks and the adapter's socket directory and
            files admit exactly this uid.
          '';
        }
      );
  options.fleet.daedalus.controllerPort = lib.mkOption {
    type = lib.types.port;
    default = 7788;
    description = ''
      The TCP port the controller accepts the other machines' links on
      (TLS, key-pinned). Opened on the LAN interface only, published to the
      LAN as the `_home-settings._tcp` SRV record, and what the controller
      tells machines to dial.
    '';
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable {
    # The control plane's own inputs, and those of the readers it runs on
    # (Prometheus, Loki). A catalog or host stack names its own.
    fleet.daedalus.metricInputs = {
      # The router's version stamp, through the host reader (fleet.gateway).
      "network.general.router" = "ROUTER_STAMP";
      "system.memory.metrics" = "MEMORY";
      "system.disks.metrics" = "DISKS";
      "system.host.metrics" = "HOST_METRICS";
      "system.build.metrics" = "BUILD_METRICS";
      "system.remote.loki" = "REMOTE_EVENTS";
      "builds.builder.loki" = "WEBHOOK_FAILURES";
      "settings.mail.loki" = "LAST_SEND";
      "communications.relay.loki" = "RELAY_LOGS";
      "monitoring.alerts.loki" = "ALERT_MAIL";
      "monitoring.metrics.tsdb" = "MONITOR_METRICS";
      "monitoring.metrics.targets" = "MONITOR_TARGETS";
      "monitoring.probes.metrics" = "MONITOR_PROBES";
      "monitoring.logs.metrics" = "MONITOR_LOGS";
      "monitoring.logs.loki" = "LOKI_STATS";
      "app.overview.metrics" = "APP_OVERVIEW";
      "app.overview.loki" = "APP_VOLUME";
      "app.access.loki" = "APP_ACCESS";
      "app.deployments.loki" = "APP_ACTIVITY";
      "app.database.metrics" = "APP_DATABASE";
      "app.vpn.metrics" = "APP_VPN";
      "app.status.metrics" = "APP_STATUS";
      "viewer.loki" = "VIEWER";
      "diagnostics.search.loki" = "LOG_SEARCH";
      "diagnostics.errors.loki" = "ERROR_SUMMARY";
      "machine.cpu.history" = "NODE_CPU";
      "shell.status.metrics" = "STATUS_METRICS";
      "network.proxy.daily" = "DAILY";
      "network.proxy.summary" = "SUMMARY";
      "network.general.history" = "HISTORY";
      "network.general.current" = "CURRENT";
      "network.outbound.metrics" = "OUTBOUND";
      # The base domain's registry record (daily/inputs/vendors.rs).
      "network.dns.registration" = "DNS_REGISTRATION";
      # The dynamic DNS name as 1.1.1.1 answers it (daily/inputs.rs).
      "network.wireguard.resolved" = "DDNS_RESOLVED";
      # Versions and their release gaps (daily/inputs.rs).
      "monitoring.jobs.version" = "JOBS_VERSION";
      "monitoring.alerts.mcp" = "GRAFANA_MCP";
      "monitoring.probes.version" = "PROBES_VERSION";
      "monitoring.logs.alloy" = "ALLOY_VERSION";
      "monitoring.logs.build.loki" = "LOKI_VERSION";
      "monitoring.metrics.version" = "PROMETHEUS_VERSION";
      # healthchecks' roster and Grafana's ruler, through the services
      # reader with each one's key (daily/inputs/services.rs), and the
      # proxy's routing table with Pocket ID's clients (inputs/routes.rs).
      "network.proxy.routes" = "PROXY_ROUTES";
      # Home › Sign-in from Pocket ID's admin lists (inputs/signin.rs).
      "home.signin.idp" = "SIGNIN_IDP";
      # Grafana's mail contact points (inputs/services.rs).
      "communications.relay.grafana" = "RELAY_GRAFANA";
      # The intercept addon's state (inputs/intercept.rs).
      "network.intercept.state" = "INTERCEPT_STATE";
      # Each VPN exit's address and forwarded port (inputs/exits.rs).
      "network.outbound.exits" = "OUTBOUND_EXITS";
      "monitoring.jobs.checks" = "HEALTHCHECKS_CHECKS";
      "monitoring.alerts.grafana" = "GRAFANA_ALERTS";
      # Cloudflare's view of the zone and the tunnel, through the sealed
      # Cloudflare reader (daily/inputs/cloudflare.rs).
      "network.dns.records" = "DNS_RECORDS";
      "network.dns.zone" = "DNS_ZONE";
      "network.dns.dnssec" = "DNS_DNSSEC";
      "network.general.wan" = "GENERAL_WAN";
      "network.wireguard.tunnel" = "INBOUND_TUNNEL";
      "network.wireguard.ingress" = "INBOUND_INGRESS";
      # Each tab's release gaps, through the feed reader (wave 6.2.3,
      # daily/inputs/releases.rs).
      "communications.matrix.feeds" = "MATRIX_FEEDS";
      "communications.proton.feeds" = "PROTON_FEEDS";
      "network.wireguard.feeds" = "INBOUND_FEEDS";
      "network.outbound.feeds" = "OUTBOUND_FEEDS";
      "network.intercept.feeds" = "INTERCEPT_FEEDS";
      "network.dns.feeds" = "DNS_FEEDS";
      "media.ryot.feeds" = "RYOT_FEEDS";
      "media.indexer.feeds" = "INDEXER_FEEDS";
      "media.cleanup.feeds" = "CLEANUP_FEEDS";
      "media.wanted.feeds" = "WANTED_FEEDS";
      "media.downloaders.feeds" = "DOWNLOADERS_FEEDS";
      "media.calibre.feeds" = "CALIBRE_FEEDS";
      "home.finance.feeds" = "FINANCE_FEEDS";
      "home.signin.feeds" = "SIGNIN_FEEDS";
      "health.nutrition.feeds" = "NUTRITION_FEEDS";
      "health.training.feeds" = "TRAINING_FEEDS";
      "health.pantry.feeds" = "PANTRY_FEEDS";
      "health.record.feeds" = "RECORD_FEEDS";
      "ai.gateway.feeds" = "GATEWAY_FEEDS";
      "ai.hermes-agent.feeds" = "HERMES_FEEDS";
      "ai.consumers.feeds" = "CONSUMERS_FEEDS";
      # System › Motherboard: the maker's BIOS releases (6.2.4).
      "system.board.feeds" = "BOARD_FEEDS";
      # The tabs' startup banners, through the log reader, and the commits
      # since them, through the feed reader (6.2.3, inputs/releases.rs).
      "system.claude.feeds" = "CLAUDE_FEEDS";
      "system.shotter.feeds" = "SHOTTER_FEEDS";
      "system.t3code.feeds" = "T3CODE_FEEDS";
      "ai.providers.feeds" = "PROVIDERS_FEEDS";
      "network.outbound.gluetun.loki" = "GLUETUN_BANNER";
      "ai.gateway.searxng.loki" = "SEARXNG_BANNER";
    };
    fleet.statePaths.${dataDir} = {
      owner = "operator";
      # The log shipper, one of the apps, is given `logs` inside it: their
      # account passes through, and reads nothing on the way.
      mode = if config.fleet.appsUser.separate then "0710" else "0700";
    };
    fleet.statePaths.${storeDir} = {
      owner = "operator";
      mode = "0700";
    };

    # LAN only: never `allowedTCPPorts`, which would open it on every
    # interface. The tunnel's peers arrive through wg-easy's DNAT instead,
    # which reaches the host over loopback.
    fleet.inboundSockets.controller = {
      inherit port;
      lanOnly = true;
    };
    # The direct line of a computer on the same network, on the same number
    # (agent/src/controller/line.rs). From anywhere else it is called through
    # the home's relay and opens its own way out: no port on the router.
    fleet.inboundSockets.controller-line = {
      inherit port;
      proto = "udp";
      lanOnly = true;
    };
    fleet.modules.wg-easy.tunnelHostPorts = [ { inherit port; } ];

    # Two names for one release: an agent before 0.48 asks for the second.
    fleet.dnsSrv =
      map
        (service: {
          inherit service port;
          target = config.fleet.wanHost;
        })
        [
          "_home-settings._tcp"
          "_daedalus-controller._tcp"
        ];

    systemd.tmpfiles.rules = [
      "d ${configDir} 0755 root root -"
      "L+ ${configDir}/config.toml - - - - ${configFile}"
      (clientDir edgeDir)
      (clientDir webDir)
      (serverDir feedsUser feedsDir)
      "d ${controllerDir} 0700 ${config.fleet.operator.user} ${config.fleet.operator.group} -"
    ]
    ++ lib.optional metricsReader (serverDir metricsUser metricsDir)
    ++ lib.optional servicesReader (serverDir servicesUser servicesDir)
    ++ lib.optional cloudflareReader (serverDir cloudflareUser cloudflareDir)
    ++ lib.optional runnersReader (serverDir runnersUser runnersDir)
    ++ lib.optional runnersReader "d ${runnersBinding} 0711 root root -"
    ++ lib.optional deployReader (serverDir deployUser deployDir)
    ++ lib.optional sourcesReader (serverDir sourcesUser sourcesDir)
    ++ lib.optional modelsDoor (clientDirOf modelsUser modelsDir)
    ++ lib.optional deployReporter (serverDir reportUser reportDir)
    ++ lib.optional directHook "d ${hookDir} 0710 ${config.fleet.operator.user} ${toString hookUser.host} -"
    # Root's alone to write; the reader traverses it to its one file.
    ++ lib.optional feedGrant "d ${feedGrantDir} 0711 root root -";

    assertions = [
      {
        # The intercept API's bridge holds the reader and the proxy alone:
        # the API answers whoever reaches it.
        assertion =
          readsIntercept
          -> (
            builtins.match "[a-z][a-z0-9-]{0,62}" interceptReader.host != null
            &&
              bridgeMembers interceptReader.bridge == lib.sort builtins.lessThan [
                "daedalus-services"
                interceptReader.host
              ]
          );
        message = "fleet.daedalus.interceptReader: ${interceptReader.bridge or ""} must be a bridge holding the services reader and ${
          interceptReader.host or "the proxy"
        } alone.";
      }
      {
        assertion =
          let
            uids = lib.attrValues config.fleet.daedalus.adapterUids;
          in
          lib.length (lib.unique uids) == lib.length uids;
        message = "fleet.daedalus.adapterUids: each adapter needs a uid of its own.";
      }
      {
        assertion = !currentWeb.exposeRemotely && currentWeb.aliases == [ ];
        message = "The controller needs a single private browser hostname.";
      }
    ];
    # Preserve the original allocation and guard. Only the primary DNS
    # name remains. The signed webhook has its own API upstream.
    fleet.isolatedBackends.daedalus-webhook = lib.mkIf directHook {
      serviceName = "daedalus-webhook";
      port = 8080;
    };
    fleet.bridgeSubnets.iso-daedalus-webhook = lib.mkIf directHook (
      config.fleet.allocations.subnet "iso-daedalus-webhook" "10.89.248.0/24"
    );
    fleet.isolatedBackends.daedalus-compare = {
      serviceName = "daedalus-edge";
      port = 8080;
    };
    fleet.traefikRoutes.daedalus.serviceUrl = lib.mkForce "http://${edgeAddress.host}:${toString edgeAddress.port}";
    fleet.bridgeSubnets.iso-daedalus-compare = config.fleet.allocations.subnet "iso-daedalus-compare" "10.89.251.0/24";
    fleet.internalBridges = [
      "iso-daedalus-compare"
    ]
    ++ lib.optional directHook "iso-daedalus-webhook"
    ++ lib.optional metricsReader "daedalus-metrics"
    ++ lib.optional modelsDoor "daedalus-models"
    ++ servicesBridges
    # Named, it is internal whether or not the read is on.
    ++ lib.optional (interceptReader != null) interceptReader.bridge;
    # The healthchecks pair bridge's pin: its subnet is guarded, so it is
    # named (site/network.json, allocations.daedalus-services-hc).
    fleet.bridgeSubnets.daedalus-services-hc = lib.mkIf (readsService "healthchecks") (
      config.fleet.allocations.subnet "daedalus-services-hc" "10.89.249.0/24"
    );
    fleet.vpnControlReader = lib.mkIf readsExits "daedalus-services";
    fleet.isolatedReaders.daedalus-services-hc = lib.mkIf (readsService "healthchecks") {
      reader = "daedalus-services";
      service = "healthchecks";
    };
    # Traefik serves its API to named source ranges only (modules/traefik
    # apiReaders); unnamed, every read the metrics reader makes there is a
    # 403. So its bridge gets a pinned subnet and that subnet is named.
    # `podman network create --ignore` never renumbers an existing bridge:
    # a host whose bridge predates the pin records the subnet it has in
    # site/network.json (allocations.daedalus-metrics).
    fleet.bridgeSubnets.daedalus-metrics = lib.mkIf traefikReader (
      config.fleet.allocations.subnet "daedalus-metrics" "10.89.250.0/24"
    );
    fleet.modules.traefik.apiReaders = lib.mkIf traefikReader [
      config.fleet.bridgeSubnets.daedalus-metrics
    ];
    # The edge image, for the adapters defined beside this file
    # (modules-reader.nix).
    fleet.daedalus.edgeAdapter = {
      image = "localhost/daedalus-edge:${edgeImage.imageTag}";
      imageStream = edgeImage;
      options = edgeOptions;
      package = edge;
    };
    fleet.logStacks.daedalus = edgeContainers;
    # The adapter has no release of its own: its Cargo version names no
    # change. It is compared as the engine commit it was built from, on the
    # engine's main; an engine read from a path names none, and the row
    # keeps the package version with no source.
    fleet.manualPins.daedalus-edge =
      let
        rev = config.fleet.daedalus.engineRevision;
      in
      {
        version = if rev == null then edge.version else rev;
        upstream = lib.mkIf (rev != null) names.repo;
        branch = lib.mkIf (rev != null) "main";
        containers = edgeContainers;
        pinnedIn = "agent/edge/Cargo.toml";
        note = "The private service adapter moves with the engine, and with it the host readers (daedalus-host-reader, daedalus-modules-host), which run the same build.";
      };
    # The metrics reader dials Prometheus (prometheus:9090), Loki
    # (loki:3100) and Traefik's API (traefik:8080) and nothing else, so it
    # sits on its own internal bridge with them: no route out, no other
    # neighbour. Their own memberships come first and stay as they are.
    fleet.networkRuns = lib.mkMerge [
      { daedalus-edge = { }; }
      (lib.mkIf metricsReader {
        daedalus-metrics.attachments = [ "daedalus-metrics" ];
      })
      (lib.mkIf promReader {
        prometheus.attachments = lib.mkAfter [ "daedalus-metrics" ];
      })
      { daedalus-feeds = { }; }
      # Its one route out, to api.cloudflare.com; no bridge to the box.
      (lib.mkIf cloudflareReader { daedalus-cloudflare = { }; })
      # Its one route out, to api.github.com.
      (lib.mkIf runnersReader { daedalus-runners = { }; })
      (lib.mkIf sourcesReader { daedalus-sources = { }; })
      # Joining recreates the gateway once.
      (lib.mkIf modelsDoor {
        daedalus-models.attachments = [ "daedalus-models" ];
        litellm.attachments = lib.mkAfter [ "daedalus-models" ];
      })
      # traefik-net: the apps' icons at app-<name>:3000 and
      # the registry through traefik. Nothing listens on it.
      (lib.mkIf deployReporter { daedalus-deploy-reporter = { }; })
      (lib.mkIf deployReader { daedalus-deploy-reader.attachments = [ "traefik" ]; })
      (lib.mkIf (promReader && config.fleet.modules.logging.enable) {
        loki.attachments = lib.mkAfter [ "daedalus-metrics" ];
      })
      # Traefik's API (traefik:8080, the bridge-only `traefik` entrypoint)
      # for the proxy tab's version and overview. Joining recreates traefik.
      (lib.mkIf traefikReader {
        traefik.attachments = lib.mkAfter [ "daedalus-metrics" ];
      })
      # The services reader's bridge: each service an active input reads
      # joins it, after its own memberships (joining recreates it once).
      (lib.mkIf servicesReader {
        daedalus-services.attachments =
          servicesBridges
          ++ lib.optionals readsExits exitLinks
          ++ lib.optional readsIntercept interceptReader.bridge;
      })
      (lib.mkIf (readsService "healthchecks") {
        healthchecks.attachments = lib.mkAfter [ (servicesBridge "healthchecks") ];
      })
      (lib.mkIf (readsService "grafana") {
        grafana.attachments = lib.mkAfter [ (servicesBridge "grafana") ];
      })
      (lib.mkIf (readsService "pocket-id") {
        pocket-id.attachments = lib.mkAfter [ (servicesBridge "pocket-id") ];
      })
    ];
    # Keep the condition above each named definition so moduleInventory can
    # attribute the image to its source without interpreting module directives.
    virtualisation.oci-containers.containers = lib.mkMerge [
      {
        daedalus-edge = mkRootlessContainer {
          inherit (edgeUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          networkVariant = "ordinary";
          environment.DAEDALUS_INGRESS = "1";
          volumes = [
            "${edgeDir}:/run/edge:ro"
            "${webDir}:/run/web:ro"
          ];
          extraOptions = edgeOptions "--check";
        };

      }
      (lib.mkIf servicesReader {
        daedalus-services = mkRootlessContainer {
          inherit (servicesUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--services-reader" ];
          environment = {
            # The controller, as this container's user namespace sees it.
            DAEDALUS_SERVICES_PEER_UID = toString config.fleet.appsUser.operatorInside;
          }
          // lib.optionalAttrs (readsService "healthchecks") {
            DAEDALUS_HEALTHCHECKS_HOST = config.fleet.webApps.healthchecks.hostname;
          }
          // lib.optionalAttrs readsExits {
            DAEDALUS_SERVICES_EXITS = lib.concatStringsSep "," exitNames;
          }
          // lib.optionalAttrs readsIntercept {
            DAEDALUS_INTERCEPT_ADDRESS = "${interceptReader.host}:${toString interceptReader.port}";
          };
          volumes = [
            "${servicesDir}:/run/queries:rw"
            "${servicesBinding}:/run/binding:ro"
          ];
          extraOptions = edgeOptions "--check-services";
        };
      })
      (lib.mkIf cloudflareReader {
        daedalus-cloudflare = mkRootlessContainer {
          inherit (cloudflareUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--cloudflare-reader" ];
          environment = {
            # The controller, as this container's user namespace sees it.
            DAEDALUS_CLOUDFLARE_PEER_UID = toString config.fleet.appsUser.operatorInside;
            DAEDALUS_CF_ZONE_ID = cf.zoneId;
          }
          // lib.optionalAttrs (config.fleet.modules.cloudflared.enable or false) {
            DAEDALUS_CF_ACCOUNT_ID = cf.accountId;
            DAEDALUS_CF_TUNNEL_ID = cf.tunnelId;
          };
          # Its socket's directory and the token: nothing else of the box.
          volumes = [
            "${cloudflareDir}:/run/queries:rw"
            "${cloudflareBinding}:/run/binding:ro"
          ];
          extraOptions = edgeOptions "--check-cloudflare";
        };
      })
      (lib.mkIf runnersReader {
        daedalus-runners = mkRootlessContainer {
          inherit (runnersUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--runner-reader" ];
          # The controller, as this container's user namespace sees it.
          environment.DAEDALUS_RUNNERS_PEER_UID = toString config.fleet.appsUser.operatorInside;
          volumes = [
            "${runnersDir}:/run/queries:rw"
            "${runnersBinding}:/run/binding:ro"
          ];
          extraOptions = edgeOptions "--check-runners";
        };
      })
      # isolation.nix supplies the one network: only Traefik and this
      # verifier. Neither the general controller API nor a token is mounted.
      (lib.mkIf directHook {
        daedalus-webhook = mkRootlessContainer {
          inherit (hookUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--github-webhook" ];
          environment = {
            WEBHOOK_HOST = hooksHost;
            WEBHOOK_UNCONFIGURED = lib.mkIf (!haveGithubApp) "1";
            CONTROLLER_UID = toString config.fleet.appsUser.operatorInside;
          };
          volumes = [
            "${hookDir}:/run/queries:ro"
          ]
          ++ lib.optional haveGithubApp "${hookBinding}:/run/binding:ro";
          extraOptions = edgeOptions "--check-webhook";
        };
      })
      (lib.mkIf deployReporter {
        daedalus-deploy-reporter = mkRootlessContainer {
          inherit (reportUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--deploy-reporter" ];
          environment.DAEDALUS_DEPLOY_PEER_UID = toString config.fleet.appsUser.operatorInside;
          volumes = [
            "${reportDir}:/run/queries:rw"
          ]
          ++ lib.optional haveGithubApp "/run/daedalus-report-binding:/run/binding:ro";
          extraOptions = edgeOptions "--check-deploy-reporter";
        };
      })
      (lib.mkIf deployReader {
        daedalus-deploy-reader = mkRootlessContainer {
          inherit (deployUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--deploy-reader" ];
          environment = {
            # The controller, as this container's user namespace sees it.
            DAEDALUS_DEPLOY_PEER_UID = toString config.fleet.appsUser.operatorInside;
          }
          // lib.optionalAttrs (config.fleet.webApps ? registry) {
            DAEDALUS_REGISTRY_URL = "https://${config.fleet.webApps.registry.hostname}";
          };
          volumes = [
            "${deployDir}:/run/queries:rw"
            "${deployBinding}:/run/binding:ro"
          ];
          extraOptions = edgeOptions "--check-deploy";
        };
      })
      (lib.mkIf sourcesReader {
        daedalus-sources = mkRootlessContainer {
          inherit (sourcesUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--sources-reader" ];
          # The controller, as this container's user namespace sees it.
          environment.DAEDALUS_SOURCES_PEER_UID = toString config.fleet.appsUser.operatorInside;
          volumes = [ "${sourcesDir}:/run/queries:rw" ];
          extraOptions = edgeOptions "--check-sources";
        };
      })
      (lib.mkIf modelsDoor {
        daedalus-models = mkRootlessContainer {
          inherit (modelsUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--models" ];
          volumes = [ "${modelsDir}:/run/models:ro" ];
          extraOptions = edgeOptions "--check-models";
        };
      })
      (lib.mkIf metricsReader {
        daedalus-metrics = mkRootlessContainer {
          inherit (metricsUser) user;
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--metrics-reader" ];
          # Only the three named storage observations can use paths, never arbitrary mounts.
          environment =
            lib.mapAttrs' (name: path: lib.nameValuePair ("DAEDALUS_STORAGE_" + lib.toUpper name) path) (
              lib.filterAttrs (
                name: _:
                builtins.elem name [
                  "photos"
                  "books"
                  "tv"
                ]
              ) config.fleet.data
            )
            //
              lib.optionalAttrs
                (
                  config.fleet.modules.logging.enable
                  && lib.any (name: builtins.elem name selectedMetrics) [
                    "diagnostics.search.loki"
                    "diagnostics.errors.loki"
                  ]
                )
                {
                  DAEDALUS_DIAGNOSTIC_READS = "1";
                }
            // lib.optionalAttrs viewerEnabled { DAEDALUS_VIEWER_SOURCES = viewerSources; }
            // lib.optionalAttrs (builtins.elem "app.access.loki" selectedMetrics) {
              # Only the applied primary host of each published app. Neither
              # caller parameters nor aliases can widen the traffic scope.
              DAEDALUS_ACCESS_HOSTS = builtins.toJSON (
                lib.mapAttrs (name: _: config.fleet.webApps.${name}.hostname) (
                  lib.filterAttrs (
                    name: app: app.stage == "live" && (config.fleet.webApps.${name}.exposeRemotely or false)
                  ) (config.fleet.apps or { })
                )
              );
            }
            // lib.optionalAttrs (builtins.elem "app.vpn.metrics" selectedMetrics) {
              DAEDALUS_VPN_OWNERS = builtins.toJSON (
                lib.mapAttrsToList (_: v: {
                  inherit (v) job;
                  inherit (config.fleet.networkPlan.${v.container}.owns) tenants;
                }) config.fleet.vpnEgress
              );
            };
          networkVariant = "ordinary";
          volumes = [ "${metricsDir}:/run/queries:rw" ];
          extraOptions = edgeOptions "--check-metrics";
        };
      })
      # Public release data only, asked anonymously: GitHub's API, Garage's
      # forge, endoflife.date and raw.githubusercontent.com, fixed in the
      # code with https, no redirects, a deadline and a byte limit on every
      # request, and an hourly allowance per provider. No credential of any
      # kind is mounted, the GitHub App's least of all; its socket directory
      # is the one mount. The rootless default network (pasta): no bridge,
      # so no neighbour container to reach; outbound by name, because CDN
      # addresses move and the address fence (workload-policy) cannot hold a
      # host name. The hosts are the code's to keep.
      {
        daedalus-feeds = mkRootlessContainer {
          image = "localhost/daedalus-edge:${edgeImage.imageTag}";
          imageStream = edgeImage;
          cmd = [ "--feed-reader" ];
          inherit (feedsUser) user;
          networkVariant = "ordinary";
          # The bindings the box's modules declare beside themselves (module.json
          # `updates.releases`), read beside the engine's own compiled tables:
          # a fact of this generation, so a store file.
          environment.DAEDALUS_RELEASES = "/run/releases.json";
          volumes = [
            "${feedsDir}:/run/feeds:rw"
            "${moduleReleases}:/run/releases.json:ro"
          ]
          ++ lib.optional feedGrant "${feedGrantDir}:/run/grant:ro";
          extraOptions = edgeOptions "--check-feeds";
        };
      }
    ];

    fleet.monitoredJobs.daedalus-controller = { };

    # The feed reader's grant (host/feeds-grant.sh opens with what it is and
    # why). Root, because the key is root's; never ordered before the reader,
    # which reads anonymously until a grant is there.
    systemd.services.daedalus-feeds-grant = lib.mkIf feedGrant {
      description = "Mint the feed reader's read-only GitHub grant";
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];
      serviceConfig = (import ../../platform/lib/hardening-lib.nix).hardening // {
        Type = "oneshot";
        ExecStart = "${feedGrantScript}/bin/daedalus-feeds-grant";
        # Four GitHub calls at 15 s each, and two revocations.
        TimeoutStartSec = "3min";
        UMask = "0077";
        ProtectSystem = "strict";
        ProtectHome = true;
        ReadWritePaths = [ feedGrantDir ];
        PrivateDevices = true;
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
        ];
        RestrictNamespaces = true;
        SystemCallArchitectures = "native";
        # CHOWN hands the file to the reader; DAC_READ_SEARCH reads it back
        # (the throttle, the token kept through an outage, the revocation).
        CapabilityBoundingSet = [
          "CAP_CHOWN"
          "CAP_DAC_READ_SEARCH"
        ];
      };
    };
    # A grant lives GitHub's hour; every 20 minutes leaves the reader one
    # with 40 left. Monotonic, so never on the hour.
    systemd.timers.daedalus-feeds-grant = lib.mkIf feedGrant {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnBootSec = "2min";
        OnUnitActiveSec = "20min";
      };
    };
    # A rotated key mints the next grant at once.
    sops.secrets = lib.mkIf feedGrant {
      "github-app-pem".restartUnits = [ "daedalus-feeds-grant.service" ];
    };
    fleet.monitoredJobs.daedalus-feeds-grant = lib.mkIf feedGrant { };

    # Every machine's metrics, through the controller: one target, each
    # series labelled with its machine.
    fleet.prometheusScrapes = [
      {
        job_name = "nodes";
        metrics_path = "/nodes/metrics";
        static_configs = [ { targets = [ "host.containers.internal:${toString statusPort}" ]; } ];
      }
    ];

    systemd.services.daedalus-services-healthchecks-key = lib.mkIf (readsService "healthchecks") (
      serviceKey "healthchecks" "Render healthchecks' key for the services reader" ''
        KEY=$(grep -m1 '^HEALTHCHECKS_API_KEY=' ${serviceKeys} | cut -d= -f2-)
      '' "$KEY"
    );
    systemd.services.daedalus-services-grafana-key = lib.mkIf (readsService "grafana") (
      serviceKey "grafana" "Render Grafana's login for the services reader" ''
        U=$(grep -m1 '^GRAFANA_USER=' ${serviceKeys} | cut -d= -f2-)
        P=$(grep -m1 '^GRAFANA_PASS=' ${serviceKeys} | cut -d= -f2-)
        test -n "$U"
        test -n "$P"
        BASIC=$(printf '%s:%s' "$U" "$P" | base64 -w0)
        unset U P
      '' "$BASIC"
    );
    systemd.services.daedalus-services-pocket-id-key = lib.mkIf (readsService "pocket-id") (
      serviceKey "pocket-id" "Render Pocket ID's key for the services reader" ''
        KEY=$(grep -m1 '^STATIC_API_KEY=' ${config.sops.secrets."pocket-id-env".path} | cut -d= -f2-)
      '' "$KEY"
    );
    # The Cloudflare token, from its one encrypted home (site/vault, rendered
    # by platform/site.nix as fleet.cloudflare.tokenEnvFile), into the
    # reader's binding: its uid's alone, 0400. Never a copy kept anywhere
    # else. The reader reads it at start, so a rotation (Settings ›
    # Integrations) restarts the container, which re-runs this render first.
    systemd.services.daedalus-cloudflare-key = lib.mkIf cloudflareReader (mkSecretRender {
      description = "Render the Cloudflare token for the Cloudflare reader";
      prep = ''
        KEY=$(grep -m1 '^CF_DNS_API_TOKEN=' ${cf.tokenEnvFile} | cut -d= -f2- | tr -d '"')
      '';
      content = "$KEY";
      gates = [ "podman-daedalus-cloudflare.service" ];
      dir = cloudflareBinding;
      file = "${cloudflareBinding}/token";
      owner = cloudflareUser.host;
      group = cloudflareUser.host;
    });
    # The run reader's tokens, projected from the github-token verb's files
    # each time it mints (daedalus-runners-tokens.path) and before the
    # reader starts.
    systemd.services.daedalus-runners-tokens = lib.mkIf runnersReader {
      description = "Project the GitHub installation tokens for the run reader";
      serviceConfig = hardening // {
        Type = "oneshot";
        ExecStart = lib.getExe (
          pkgs.writeShellApplication {
            name = "daedalus-runners-tokens";
            runtimeInputs = [
              pkgs.jq
              pkgs.coreutils
            ];
            text = builtins.readFile ./host/runners-tokens.sh;
          }
        );
        Environment = [
          "TOKEN_DIR=${githubTokenDir}"
          "OUT_DIR=${runnersBinding}"
          "READER_UID=${toString runnersUser.host}"
        ];
        UMask = "0077";
        ProtectSystem = "strict";
        ProtectHome = true;
        ReadWritePaths = [ runnersBinding ];
        PrivateNetwork = true;
        CapabilityBoundingSet = [
          "CAP_CHOWN"
          "CAP_DAC_READ_SEARCH"
        ];
      };
    };
    systemd.paths.daedalus-runners-tokens = lib.mkIf runnersReader {
      wantedBy = [ "multi-user.target" ];
      pathConfig.PathChanged = [
        "${githubTokenDir}/installation.json"
        "${githubTokenDir}/installations.json"
      ];
    };
    systemd.services.podman-daedalus-runners = lib.mkIf runnersReader {
      requires = [ "daedalus-runners-tokens.service" ];
      after = [ "daedalus-runners-tokens.service" ];
    };
    systemd.services.podman-daedalus-cloudflare = lib.mkIf cloudflareReader {
      requires = [ "daedalus-cloudflare-key.service" ];
      after = [ "daedalus-cloudflare-key.service" ];
    };
    sops.templates."cloudflare-api-token.env".restartUnits = lib.mkIf cloudflareReader [
      "podman-daedalus-cloudflare.service"
    ];
    systemd.services.podman-daedalus-services =
      let
        keys = map (c: "daedalus-services-${c}-key.service") servicesRead;
      in
      lib.mkIf servicesReader {
        requires = keys;
        after = keys;
      };

    # Shown as every reader is: its log stream, a
    # failure mails, and the daedalus-edge row is its version.
    fleet.monitoredJobs.daedalus-host-reader = lib.mkIf hostReader { };
    systemd.services.daedalus-host-reader = lib.mkIf hostReader {
      description = "Daedalus host reader: Pi-hole's API and the router's version stamp, for the controller";
      wantedBy = [ "multi-user.target" ];
      after = [ "pihole-ftl.service" ];
      serviceConfig = hardening // {
        Type = "simple";
        ExecStart = "${lib.getExe edge} --host-reader";
        DynamicUser = true;
        # The socket's directory: traversable by the controller, which
        # connects; the reader answers the operator's uid alone.
        RuntimeDirectory = baseNameOf hostDir;
        RuntimeDirectoryMode = "0711";
        ReadWritePaths = [ hostDir ];
        Environment = [
          "DAEDALUS_HOST_PEER_UID=${toString config.fleet.operator.uid}"
          "DAEDALUS_HOST_GATEWAY=${config.fleet.gateway}"
        ];
        Restart = "always";
        RestartSec = "5s";
        # Two addresses: FTL on the loopback (its port is the reader's code)
        # and the router (port 80, likewise). Nothing else, no name to look up.
        IPAddressDeny = "any";
        IPAddressAllow = [
          "127.0.0.1"
          config.fleet.gateway
        ];
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
        ];
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateDevices = true;
        ProtectProc = "invisible";
        ProcSubset = "pid";
        CapabilityBoundingSet = "";
        AmbientCapabilities = "";
        RestrictNamespaces = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [
          "@system-service"
          "~@privileged @resources"
        ];
        UMask = "0077";
      };
    };

    systemd.services.daedalus-controller = {
      description = "Daedalus controller: the agent on the box, the control plane";
      wantedBy = [ "multi-user.target" ];
      after = [
        "network-online.target"
        "state-paths.service"
        config.fleet.operator.userService
      ];
      wants = [
        "network-online.target"
        "state-paths.service"
        config.fleet.operator.userService
      ];
      # systemctl / systemd-run / loginctl for its user units, ps for the
      # process count, ss for the open ports; /run/wrappers as on every
      # operator-run unit (and on the Claude unit's PATH, which is this
      # one's); the tools of the list (platform/tools) by the running
      # system's path, so that a new version of one restarts nothing here;
      # and what a resumed session runs under: util-linux's `script` for the PTY
      # the CLI needs, sed and grep for its log filter; and `nix-store` (the
      # daemon's own nix), which pins each unit's claude.
      path = [
        "/run/wrappers"
        config.systemd.package
        pkgs.procps
        pkgs.iproute2
        pkgs.coreutils
        pkgs.util-linux
        pkgs.gnused
        pkgs.gnugrep
        config.nix.package
        "/run/current-system/sw"
      ];
      restartTriggers = [ configFile ];
      serviceConfig = hardening // {
        Type = "simple";
        User = config.fleet.operator.user;
        Group = config.fleet.operator.group;
        WorkingDirectory = dataDir;
        Environment = [
          "DAEDALUS_EDGE_SOCKET=${edgeDir}/core.sock"
          # The uids the controller admits on the edge's sockets and expects
          # serving the metrics reader's (adapterUids).
          "DAEDALUS_EDGE_UID=${toString edgeUser.host}"
          "DAEDALUS_CONTROLLER_STORE=${storeDir}/core.sqlite"
          "DAEDALUS_CONTROLLER_SITE=${config.fleet.config.repo}/site"
          "DAEDALUS_CONTROLLER_EXPORT=/run/daedalus-export"
          "HOME=${config.fleet.operator.home}"
          "XDG_RUNTIME_DIR=${config.fleet.operator.runtimeDir}"
          # glibc keeps an arena per busy thread, up to 8 a core, and gives
          # little of one back; 14 were mapped at the 380 MB peaks.
          "MALLOC_ARENA_MAX=2"
        ]
        ++ map (input: "DAEDALUS_${metricInputs.${input}}_SOCKET=${inputSocket input}") selectedMetrics
        ++ lib.optional metricsReader "DAEDALUS_QUERY_UID=${toString metricsUser.host}"
        # The metrics reader itself, for what the controller asks it outside
        # a tab input: the MCP monitoring tools (agent/src/service/web/mcp/ops.rs).
        ++ lib.optional metricsReader "DAEDALUS_METRICS_SOCKET=${metricsDir}/metrics.sock"
        # The pinned versions the stacks hand over by name
        # (fleet.dashboard.<id>.env, `*_VERSION`), each as DAEDALUS_<name>:
        # what a whole-tab composer reports as running
        # (agent/src/service/web/compose.rs).
        ++ lib.mapAttrsToList (name: value: "DAEDALUS_${name}=${value}") (
          lib.filterAttrs (name: _: lib.hasSuffix "_VERSION" name || name == "MINECRAFT_PAPER_BUILD") (
            lib.foldl' (all: d: all // d.env) { } (lib.attrValues config.fleet.dashboard)
          )
        )
        # What else the module boards' tab reads take (`tab.read`,
        # agent/src/service/web/boards/facts.rs `Facts::env`), each as
        # DAEDALUS_<name>, quoted as below: the box's identity, the router and
        # the ddns job, and the stacks' non-version values the boards draw.
        ++ lib.mapAttrsToList (name: value: builtins.toJSON "DAEDALUS_${name}=${value}") (
          lib.filterAttrs (_: value: value != null && value != "") (
            {
              BASE_DOMAIN = config.fleet.baseDomain;
              ROUTER_PRODUCT = config.fleet.daedalus.routerProduct;
              ROUTER_ADMIN_URL = config.fleet.daedalus.routerAdminUrl;
              DDNS_HOST = lib.head (config.services.ddclient.domains ++ [ "" ]);
              DDNS_INTERVAL = config.services.ddclient.interval;
              DDCLIENT_VERSION = config.services.ddclient.package.version;
              # Actions › Runners: runners exist once the GitHub App does.
              RUNNERS_CONFIGURED = if haveGithubApp then "1" else null;
            }
            // lib.getAttrs (lib.filter (name: boardEnv ? ${name}) [
              "GETBASED_REV"
              "GETBASED_AGENTS_REV"
              "INTERCEPT_TENANTS"
            ]) boardEnv
          )
        )
        # The module pages this box's UI is built with, `{ module: [file] }`:
        # which tabs a board answers, and which page slices are the host's
        # own code (agent/src/service/web/boards.rs `Inventory`).
        ++ [ "DAEDALUS_CONTROLLER_MODULE_PAGES=${modulePagesFile}" ]
        # Quoted as NixOS quotes `environment` (toJSON): unquoted, systemd
        # splits Environment= at whitespace, and OIDC_PROVIDER_NAME = "Pocket
        # ID" reached the controller as "Pocket".
        ++ lib.mapAttrsToList (
          name: value: builtins.toJSON "DAEDALUS_SETTINGS_${name}=${value}"
        ) settingsFacts
        ++ lib.optionals servicesReader [
          "DAEDALUS_SERVICES_UID=${toString servicesUser.host}"
          "DAEDALUS_SERVICES_SOCKET=${servicesDir}/services.sock"
        ]
        ++ lib.optionals cloudflareReader [
          "DAEDALUS_CLOUDFLARE_UID=${toString cloudflareUser.host}"
          # The Cloudflare reader itself, for Settings › General's zone list
          # (settings.zones, agent/src/service/web/site.rs).
          "DAEDALUS_CLOUDFLARE_SOCKET=${cloudflareDir}/cloudflare.sock"
        ]
        # Where site.get's Grafana link points (fleet.dashboard.monitoring).
        ++ lib.optional (
          config.fleet.dashboard ? monitoring
        ) "DAEDALUS_DEPLOY_GRAFANA_URL=${config.fleet.dashboard.monitoring.env.GRAFANA_URL}"
        ++ lib.optionals runnersReader [
          "DAEDALUS_RUNNER_READER=${runnersDir}/runners.sock"
          "DAEDALUS_RUNNERS_UID=${toString runnersUser.host}"
          # Where the runner-github verb publishes a registration's config.
          "DAEDALUS_RUNNER_JIT_DIR=${runnerJitDir}"
        ]
        ++ lib.optionals directHook [
          "DAEDALUS_WEBHOOK_UID=${toString hookUser.host}"
          "DAEDALUS_WEBHOOK_SOCKET=${hookDir}/webhook.sock"
        ]
        ++ lib.optionals deployReporter [
          "DAEDALUS_DEPLOY_REPORTER=${reportDir}/reporter.sock"
          "DAEDALUS_DEPLOY_REPORTER_UID=${toString reportUser.host}"
          "DAEDALUS_CONTROL_PLANE_HOST=${currentWeb.hostname}"
        ]
        ++ lib.optionals deployReader [
          "DAEDALUS_DEPLOY_READER=${deployDir}/deploy.sock"
          "DAEDALUS_DEPLOY_READER_UID=${toString deployUser.host}"
        ]
        ++ lib.optionals sourcesReader [
          "DAEDALUS_SOURCES_SOCKET=${sourcesDir}/sources.sock"
          "DAEDALUS_SOURCES_UID=${toString sourcesUser.host}"
        ]
        ++ lib.optionals modelsDoor [
          "DAEDALUS_MODELS_SOCKET=${modelsDir}/models.sock"
          "DAEDALUS_MODELS_URL=http://daedalus-models:8080"
          "DAEDALUS_MODELS_UID=${toString modelsUser.host}"
        ]
        ++ lib.optional readsExits "DAEDALUS_SERVICES_EXITS=${lib.concatStringsSep "," exitNames}"
        ++ lib.optional viewerEnabled (builtins.toJSON ("DAEDALUS_VIEWER_SOURCES=" + viewerSources))
        ++ [
          "DAEDALUS_FEED_SOCKET=${feedsDir}/feed.sock"
          "DAEDALUS_FEEDS_UID=${toString feedsUser.host}"
          "DAEDALUS_CONTROLLER_IMAGE_LABELS=${imageDir}/labels.json"
        ]
        ++ [
          "DAEDALUS_WEB_SOCKET=${webDir}/web.sock"
          "DAEDALUS_MCP_VERBS=${verbsDir}"
          "DAEDALUS_WEB_ASSETS=${assets}"
          "DAEDALUS_WEB_HOST=${currentWeb.hostname}"
          (builtins.toJSON "DAEDALUS_WEB_CSP=${csp}")
        ]
        ++ lib.optional config.fleet.noDomain "DAEDALUS_NO_DOMAIN=1";
        ExecStart = "${lib.getExe agent} run";
        Restart = "always";
        RestartSec = "5s";
        # Each machine's link a thread and a descriptor, up to 64 admitted
        # and 32 in the handshake; beside telemetry and the session's tools.
        LimitNOFILE = 4096;

        # The root helper is its only way to root (root-helper.nix), so
        # it may not take another: no setuid (sudo is on its PATH for the
        # Claude units, which the USER manager runs — not this process's
        # children, so none of this reaches them). It writes its own state
        # and its socket's directory and nothing else; everything it asks
        # of systemd, logind or the nix daemon goes over a socket, which a
        # read-only filesystem does not stop. What runs under exactly this:
        # `systemctl --user`, `systemd-run --user`,
        # `loginctl`, `nix-store --add-root`, `claude --version`. No
        # MemoryDenyWriteExecute or syscall filter: `claude` (a JIT) runs
        # under it.
        ProtectSystem = "strict";
        ProtectHome = "read-only";
        ReadWritePaths = [
          dataDir
          controllerDir
          edgeDir
          webDir
          storeDir
        ]
        ++ lib.optional directHook hookDir
        ++ lib.optional modelsDoor modelsDir;
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
          # getifaddrs, for the machine's addresses.
          "AF_NETLINK"
        ];
        RestrictNamespaces = true;
      };
      unitConfig = {
        StartLimitBurst = 20;
        StartLimitIntervalSec = 600;
      };
    };
  };
}
