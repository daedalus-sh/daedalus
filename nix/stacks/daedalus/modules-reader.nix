# The modules reader (agent/edge/src/modules.rs): the tabs of the leaf
# modules (waves 6.1.4 and 6.1.5: Pantry, Record, Photos, Files, Tools,
# MeTube, Jellyfin, Calibre, Open WebUI, Seerr, n8n, Home Assistant, the
# VPN group, the gateway's ledger), read from each service's own API, by
# the registered paths of agent/queries/src/service/registry.rs, and
# projected in the reader (agent/queries/src/service/reader.rs).
#
# Its own container and uid, apart from the services reader: what it holds
# is the keys of these modules alone. It dials each service directly on an
# internal bridge: one it shares with the services that trust no header, and
# a pinned pair bridge of its own with each isolated one (which signs in
# whoever an identity header names; the reader sends none, and its tests
# assert it). A service joins only when an active input reads it, so a
# switch with none of these inputs on recreates nothing.
#
# The controller dials its socket for each input this reads
# (`fleet.daedalus.modulesSockets`, controller.nix `inputSocket`); an input
# whose module this host does not run, or whose key it does not hold, is
# disabled.
#
# Home Assistant runs on the host's network, which no internal bridge
# reaches: a second instance of the same reader, a host unit, reads it on the
# loopback (`daedalus-modules-host`, below).
{
  config,
  lib,
  mkRootlessContainer,
  mkSecretRender,
  hostUid,
  ...
}:

let
  cfg = config.fleet.daedalus;
  uid = cfg.adapterUids.modules;
  host = hostUid uid;
  dir = "/run/daedalus-modules-ipc";
  binding = "/run/daedalus-modules-binding";
  # Each service it reads, by its id (reader.rs `Service::id`, also its web
  # app's name): the module that runs it; the dashboard service keys it is
  # read with (none, one, or a user and a password sent as Basic); whether
  # it is asked under its published hostname (Nextcloud answers its trusted
  # domains alone); and an isolated one's pair bridge pin. That bridge is
  # guarded with its subnet (platform/isolation.nix `isolatedReaders`), so
  # pinned; a host whose bridge predates the pin names the one it has
  # (site/network.json, allocations.daedalus-modules-<service>). A service
  # read under a second id (one key per input) names the web app it is
  # (`app`).
  serviceTable = {
    grocy = {
      module = "grocy";
      keys = [ "GROCY_API_KEY" ];
      pin = "10.89.246.0/24";
    };
    stirling-pdf.module = "stirling-pdf";
    metube.module = "metube";
    getbased-rag = {
      module = "getbased";
      pin = "10.89.245.0/24";
    };
    immich = {
      module = "immich";
      keys = [ "IMMICH_API_KEY" ];
    };
    nextcloud = {
      module = "nextcloud";
      keys = [ "NEXTCLOUD_KEY" ];
      published = true;
    };
    jellyfin = {
      module = "tv";
      keys = [ "JELLYFIN_API_KEY" ];
    };
    calibre-web = {
      module = "calibre-web";
      keys = [
        "CALIBREWEB_USER"
        "CALIBREWEB_PASS"
      ];
      pin = "10.89.244.0/24";
    };
    open-webui = {
      module = "open-webui";
      keys = [ "OPENWEBUI_KEY" ];
    };
    seerr = {
      module = "seerr";
      keys = [ "SEERR_API_KEY" ];
    };
    n8n = {
      module = "n8n";
      keys = [ "N8N_API_KEY" ];
    };
    # On the host's own network: read by the host instance (below).
    home-assistant = {
      module = "home-assistant";
      keys = [ "HASS_API_KEY" ];
      onHost = true;
    };
    # Tenants of a VPN exit's namespace: dialled at the exit's end of this
    # reader's private link to it (`exitTenant`, below).
    bazarr = {
      module = "tv";
      keys = [ "BAZARR_API_KEY" ];
      exit = true;
    };
    subgen = {
      module = "tv";
      exit = true;
    };
    nzbget = {
      module = "tv";
      exit = true;
    };
    shelfmark = {
      module = "shelfmark";
      exit = true;
    };
    # The gateway, read with a virtual key of the reader's own per input
    # (`gatewayKey`, a `fleet.services.gatewayClients` entry this module
    # declares, below), whose user holds LiteLLM's read-only admin role: it
    # sees the whole ledger and key list, may call no model and change
    # nothing. Never the `claude` key, nor the master key.
    litellm = {
      module = "litellm";
      gatewayKey = "daedalus-gateway";
    };
    litellm-hermes = {
      module = "litellm";
      app = "litellm";
      gatewayKey = "daedalus-hermes-agent";
    };
    # Behind a login: the user and password, as Basic's encoding, which the
    # reader posts to its login alone (reader.rs `Auth::Session`).
    qbittorrent = {
      module = "tv";
      keys = [
        "QBT_USER"
        "QBT_PASS"
      ];
      exit = true;
    };
  };
  svc =
    name:
    {
      keys = [ ];
      published = false;
      pin = null;
      onHost = false;
      exit = false;
      app = name;
      gatewayKey = null;
    }
    // serviceTable.${name};
  # Each input: its tag, the service it reads, and the modules besides the
  # service's own that it is a tab of (`modules`).
  reads = {
    "health.pantry.grocy" = {
      tag = "PANTRY_GROCY";
      service = "grocy";
    };
    "home.tools.stirling" = {
      tag = "TOOLS_STIRLING";
      service = "stirling-pdf";
    };
    "media.downloaders.metube" = {
      tag = "DOWNLOADS_METUBE";
      service = "metube";
    };
    "health.record.rag" = {
      tag = "RECORD_RAG";
      service = "getbased-rag";
    };
    "home.photos.immich" = {
      tag = "PHOTOS_IMMICH";
      service = "immich";
    };
    "home.files.nextcloud" = {
      tag = "FILES_NEXTCLOUD";
      service = "nextcloud";
    };
    "media.jellyfin.server" = {
      tag = "JELLYFIN_SERVER";
      service = "jellyfin";
    };
    "media.calibre.stats" = {
      tag = "CALIBRE_STATS";
      service = "calibre-web";
    };
    "ai.consumers.open-webui" = {
      tag = "CONSUMERS_OPEN_WEBUI";
      service = "open-webui";
    };
    "media.wanted.seerr" = {
      tag = "WANTED_SEERR";
      service = "seerr";
    };
    "ai.consumers.n8n" = {
      tag = "CONSUMERS_N8N";
      service = "n8n";
    };
    "home.house.assistant" = {
      tag = "HOUSE_ASSISTANT";
      service = "home-assistant";
    };
    # Bazarr's read asks Subgen too: unbound, its GET reads as unanswered.
    "media.wanted.bazarr" = {
      tag = "WANTED_BAZARR";
      service = "bazarr";
      also = [ "subgen" ];
    };
    "media.downloaders.nzbget" = {
      tag = "DOWNLOADS_NZBGET";
      service = "nzbget";
    };
    "media.downloaders.shelfmark" = {
      tag = "DOWNLOADS_SHELFMARK";
      service = "shelfmark";
    };
    "media.downloaders.qbittorrent" = {
      tag = "DOWNLOADS_QBITTORRENT";
      service = "qbittorrent";
    };
    "ai.gateway.ledger" = {
      tag = "GATEWAY_LEDGER";
      service = "litellm";
    };
    "ai.hermes-agent.gateway" = {
      tag = "HERMES_GATEWAY";
      service = "litellm-hermes";
      modules = [ "hermes-agent" ];
    };
  };
  web = service: config.fleet.webApps.${(svc service).app};
  isolated = service: (web service).isolated or false;
  # A VPN tenant: the exit whose namespace it listens in, when it names this
  # reader among its readers, and that exit's private link to this reader
  # (platform/lib/exit-links.nix, `fleet.privateExitLinks`), at whose exit
  # end it is dialled. Read from the listeners and the links, never from
  # the network plan, which this module's own runs feed.
  exitTenant =
    service:
    let
      listeners = config.fleet.services.exitListeners;
      exits = lib.filter (
        exit: lib.any (t: t.name == service && builtins.elem "daedalus-modules" t.readers) listeners.${exit}
      ) (builtins.attrNames listeners);
      exit = lib.head exits;
      links = lib.filter (
        b:
        config.fleet.privateExitLinks.${b}.reader == "daedalus-modules"
        && config.fleet.privateExitLinks.${b}.owner == exit
      ) (builtins.attrNames config.fleet.privateExitLinks);
      tenant = lib.findFirst (t: t.name == service) null listeners.${exit};
    in
    if exits == [ ] || links == [ ] then
      null
    else
      {
        address = "${config.fleet.allocations.peer (lib.head links) "exit"}:${toString tenant.port}";
      };
  # A host service's port: the one its web app is dialled at through
  # `host.containers.internal`, which the host instance dials on the loopback.
  hostPort =
    service:
    let
      url = (web service).serviceUrl or null;
      m =
        if url == null then null else builtins.match "http://host[.]containers[.]internal:([0-9]+)/?" url;
    in
    if m == null then null else lib.head m;
  active = builtins.attrNames (
    lib.filterAttrs (
      input: owner:
      builtins.elem owner [
        "rust"
        "both"
      ]
      && reads ? ${input}
    ) cfg.dispatch
  );
  reachable =
    input:
    let
      name = reads.${input}.service;
      s = svc name;
    in
    lib.all (m: config.fleet.modules.${m}.enable or false) (
      [ s.module ] ++ reads.${input}.modules or [ ]
    )
    && (
      if s.exit then
        exitTenant name != null
      else
        config.fleet.webApps ? ${s.app}
        && (
          if s.onHost then
            hostPort name != null
          else
            (web name).serviceName != null && (!(isolated name) || s.pin != null)
        )
    )
    && (s.keys == [ ] || config.sops.secrets ? daedalus-service-keys);
  read = builtins.filter reachable active;
  onHost = input: (svc reads.${input}.service).onHost;
  # The container's services, and the host instance's.
  readServices =
    input:
    [ reads.${input}.service ]
    ++ lib.filter (name: (svc name).exit && exitTenant name != null) (reads.${input}.also or [ ]);
  services = lib.unique (lib.concatMap readServices (lib.filter (i: !(onHost i)) read));
  # The bridged ones: a VPN tenant is reached over its exit's link instead.
  bridged = lib.filter (name: !(svc name).exit) services;
  hostServices = lib.unique (map (input: reads.${input}.service) (lib.filter onHost read));
  keyed = builtins.filter (name: (svc name).keys != [ ] || (svc name).gatewayKey != null) services;
  gatewayKeyed = builtins.filter (name: (svc name).gatewayKey != null) services;
  gatewayClient = name: config.fleet.services.gatewayClients.${(svc name).gatewayKey};
  bridge = service: if isolated service then "daedalus-modules-${service}" else "daedalus-modules";
  bridges = lib.unique (map bridge bridged);
  pairs = builtins.filter isolated bridged;
  on = services != [ ];
  hostOn = hostServices != [ ];
  hostDir = "/run/daedalus-modules-host";
  hostBinding = "/run/daedalus-modules-host-binding";
  edge = cfg.edgeAdapter;
  inherit (import ../../platform/lib/hardening-lib.nix) hardening;
  serviceKeys = config.sops.secrets.daedalus-service-keys.path;
  # A key file's content: the one key, or a user and password as Basic, or
  # the gateway key minted for it (the gateway's own key file, whose
  # generator it is ordered after).
  keyPrep =
    name:
    let
      inherit ((svc name)) keys;
      grep = k: "$(grep -m1 '^${k}=' ${serviceKeys} | cut -d= -f2-)";
      client = gatewayClient name;
    in
    if (svc name).gatewayKey != null then
      ''
        KEY=$(grep -m1 '^${client.envVar}=' ${client.secretsFile} | cut -d= -f2-)
      ''
    else if builtins.length keys == 1 then
      ''
        KEY=${grep (lib.head keys)}
      ''
    else
      ''
        U=${grep (lib.elemAt keys 0)}
        P=${grep (lib.elemAt keys 1)}
        test -n "$U"
        test -n "$P"
        KEY=$(printf '%s:%s' "$U" "$P" | base64 -w0)
        unset U P
      '';
in
{
  options.fleet.daedalus.adapterUids.modules = lib.mkOption {
    type = lib.types.ints.between 1 65535;
    default = 64010;
    description = ''
      The container uid the `daedalus-modules` adapter runs as, mapped into
      the operator's subordinate range (`hostUid`). Never 0, which is the
      operator, and none another container runs as.
    '';
  };
  options.fleet.daedalus.edgeAdapter = lib.mkOption {
    type = lib.types.raw;
    internal = true;
    description = ''
      The edge image every adapter container runs (controller.nix): `image`,
      `imageStream` and `options` (the podman options given a health check),
      and `package`, the binary itself, which a host instance runs.
    '';
  };
  options.fleet.daedalus.modulesSockets = lib.mkOption {
    type = lib.types.attrsOf lib.types.str;
    internal = true;
    default = { };
    description = ''
      The socket each active input of the modules reader is given, or
      `disabled` when its module or key is not on this host.
    '';
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable (
    lib.mkMerge [
      {
        fleet.daedalus.metricInputs = lib.mapAttrs (_: r: r.tag) reads;
        fleet.daedalus.modulesSockets = lib.genAttrs active (
          input:
          if !(reachable input) then
            "disabled"
          else if onHost input then
            "${hostDir}/modules.sock"
          else
            "${dir}/modules.sock"
        );
      }
      (lib.mkIf on {
        systemd.tmpfiles.rules = [
          "d ${dir} 0770 ${config.fleet.operator.user} ${toString host} -"
        ];
        fleet.internalBridges = bridges;
        fleet.bridgeSubnets = lib.genAttrs (map bridge pairs) (
          b: config.fleet.allocations.subnet b (svc (lib.removePrefix "daedalus-modules-" b)).pin
        );
        fleet.isolatedReaders = lib.genAttrs (map bridge pairs) (b: {
          reader = "daedalus-modules";
          service = (web (lib.removePrefix "daedalus-modules-" b)).serviceName;
        });
        # Each service joins after its own memberships: joining recreates it
        # once. A web app read under two ids joins once.
        fleet.networkRuns = lib.mkMerge (
          [ { daedalus-modules.attachments = bridges; } ]
          ++ map (j: { ${j.run}.attachments = lib.mkAfter [ j.bridge ]; }) (
            lib.unique (
              map (service: {
                run = (web service).serviceName;
                bridge = bridge service;
              }) bridged
            )
          )
        );
        # The gateway's keys, one per input that reads it: read-only.
        fleet.services.gatewayClients = lib.listToAttrs (
          map (name: {
            name = (svc name).gatewayKey;
            value = {
              role = "proxy_admin_viewer";
              models = [ "no-default-models" ];
            };
          }) gatewayKeyed
        );
        virtualisation.oci-containers.containers.daedalus-modules = mkRootlessContainer {
          user = "${toString uid}:${toString uid}";
          inherit (edge) image imageStream;
          cmd = [ "--modules-reader" ];
          environment = {
            # The controller, as this container's user namespace sees it.
            DAEDALUS_MODULES_PEER_UID = "0";
            DAEDALUS_MODULES_SERVICES = lib.concatMapStringsSep "," (
              service:
              if (svc service).exit then
                "${service}=${(exitTenant service).address}"
              else
                "${service}=${(web service).serviceName}:${toString (web service).port}"
                + lib.optionalString (svc service).published "@${(web service).hostname}"
            ) services;
          };
          volumes = [
            "${dir}:/run/queries:rw"
          ]
          ++ lib.optional (keyed != [ ]) "${binding}:/run/binding:ro";
          extraOptions = edge.options "--check-modules";
        };
        # One key file per keyed service: its uid's alone, 0400.
        systemd.services = lib.mkMerge (
          map (name: {
            "daedalus-modules-${name}-key" = mkSecretRender (
              {
                description = "Render ${name}'s key for the modules reader";
                prep = keyPrep name;
                content = "$KEY";
                gates = [ "podman-daedalus-modules.service" ];
                dir = binding;
                file = "${binding}/${name}";
                owner = host;
                group = host;
              }
              // lib.optionalAttrs ((svc name).gatewayKey != null) {
                # The gateway's key generator (its provider's), which needs
                # no gateway up.
                after = [ "litellm-key-secrets.service" ];
                wants = [ "litellm-key-secrets.service" ];
              }
            );
          }) keyed
          ++ [
            {
              podman-daedalus-modules =
                let
                  units = map (name: "daedalus-modules-${name}-key.service") keyed;
                in
                {
                  requires = units;
                  after = units;
                };
              daedalus-controller.serviceConfig.Environment = [
                "DAEDALUS_MODULES_UID=${toString host}"
              ];
            }
          ]
        );
        fleet.logStacks.daedalus = [ "daedalus-modules" ];
        fleet.manualPins.daedalus-edge.containers = [ "daedalus-modules" ];
      })
      # The host instance: the services on the host's own network (Home
      # Assistant), which no internal bridge reaches. A dynamic user in the
      # host's namespace, as the host reader is (controller.nix), allowed the
      # loopback alone; its keys are credentials systemd hands it, rendered
      # root's alone. The controller takes the owner of its socket's
      # directory as its uid (`inputs/modules.rs`).
      (lib.mkIf hostOn {
        systemd.services = lib.mkMerge (
          map (name: {
            "daedalus-modules-host-${name}-key" = mkSecretRender {
              description = "Render ${name}'s key for the modules reader's host instance";
              prep = keyPrep name;
              content = "$KEY";
              gates = [ "daedalus-modules-host.service" ];
              dir = hostBinding;
              file = "${hostBinding}/${name}";
              owner = "root";
              group = "root";
            };
          }) hostServices
          ++ [
            {
              daedalus-modules-host =
                let
                  units = map (name: "daedalus-modules-host-${name}-key.service") hostServices;
                in
                {
                  description = "Daedalus modules reader, host instance: the module services on the host's network, for the controller";
                  wantedBy = [ "multi-user.target" ];
                  requires = units;
                  after = units;
                  serviceConfig = hardening // {
                    Type = "simple";
                    ExecStart = "${lib.getExe edge.package} --modules-host-reader";
                    DynamicUser = true;
                    # The socket's directory: traversable by the controller,
                    # which connects; the reader answers the operator's uid
                    # alone.
                    RuntimeDirectory = baseNameOf hostDir;
                    RuntimeDirectoryMode = "0711";
                    ReadWritePaths = [ hostDir ];
                    LoadCredential = map (name: "${name}:${hostBinding}/${name}") hostServices;
                    Environment = [
                      "DAEDALUS_MODULES_PEER_UID=${toString config.fleet.operator.uid}"
                      "DAEDALUS_MODULES_SERVICES=${
                        lib.concatMapStringsSep "," (name: "${name}=127.0.0.1:${hostPort name}") hostServices
                      }"
                    ];
                    Restart = "always";
                    RestartSec = "5s";
                    IPAddressDeny = "any";
                    IPAddressAllow = [ "127.0.0.1" ];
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
            }
          ]
        );
        # Shown as every reader is: its log stream, a failure mails, and the
        # daedalus-edge row is its version (the same build; its note names
        # this unit).
        fleet.daedalus.viewer.units = [ "daedalus-modules-host" ];
        fleet.monitoredJobs.daedalus-modules-host = { };
      })
    ]
  );
}
