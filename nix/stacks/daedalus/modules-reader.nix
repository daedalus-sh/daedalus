# The modules reader (agent/edge/src/modules.rs): the tabs of the leaf
# modules (waves 6.1.4 and 6.1.5: Pantry, Record, Photos, Files, Tools,
# MeTube, Jellyfin, Calibre, Open WebUI, Seerr, n8n, Home Assistant, the
# VPN group, the gateway's ledger, Sonarr, Radarr, Prowlarr, and the
# registries' catalog and package counts; 6.1.2: the gateway's routing table
# and Subgen's status), read from each service's own API, by the registered
# paths of agent/queries/src/service/registry.rs, and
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
#
# Declared calls (D19, `fleet.daedalus.calls`): a module that is not the
# engine's declares, in its own repo, the services its page reads and the
# GETs it makes of them; this reader makes those alone, with the key it
# holds, and hands back the declared fields
# (agent/queries/src/service/calls.rs). Their services join, bridge and key
# as the table's above do; the table itself is one JSON file the reader and
# the controller read at start.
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
    # The routing table, `/model/info`, with a key of its own (`client`):
    # LiteLLM lists a key the models it may call, so this one names every
    # model (`all-proxy-models`), and its `allowedRoutes` lets it call
    # `/model/info` alone, whatever the models say: no completion, no ledger,
    # no key list. It holds no role, so it sees what any key would, nothing
    # an admin's view adds.
    litellm-routes = {
      module = "litellm";
      app = "litellm";
      gatewayKey = "daedalus-gateway-routes";
      client = {
        role = null;
        models = [ "all-proxy-models" ];
        allowedRoutes = [ "/model/info" ];
      };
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
    # The *arrs, in the VPN exit's namespace, each with its own API key.
    sonarr = {
      module = "tv";
      keys = [ "SONARR_API_KEY" ];
      exit = true;
    };
    radarr = {
      module = "tv";
      keys = [ "RADARR_API_KEY" ];
      exit = true;
    };
    prowlarr = {
      module = "tv";
      keys = [ "PROWLARR_API_KEY" ];
      exit = true;
    };
    # The engine's registries: their catalog and stats are anonymous.
    registry.module = "registry";
    verdaccio.module = "verdaccio";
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
      # The gateway client its `gatewayKey` declares: read-only, no model.
      client = readOnlyClient;
    }
    // serviceTable.${name};
  readOnlyClient = {
    role = "proxy_admin_viewer";
    models = [ "no-default-models" ];
  };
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
    # AI › Gateway's and AI › Providers' routing table, `/model/info`; the
    # Providers read asks Subgen's `/status` too, for the box's row.
    "ai.gateway.routes" = {
      tag = "GATEWAY_ROUTES";
      service = "litellm-routes";
    };
    "ai.providers.routing" = {
      tag = "PROVIDERS_ROUTING";
      service = "litellm-routes";
      also = [ "subgen" ];
    };
    "ai.hermes-agent.gateway" = {
      tag = "HERMES_GATEWAY";
      service = "litellm-hermes";
      modules = [ "hermes-agent" ];
    };
    "media.wanted.sonarr" = {
      tag = "WANTED_SONARR";
      service = "sonarr";
    };
    "media.wanted.radarr" = {
      tag = "WANTED_RADARR";
      service = "radarr";
    };
    "media.indexer.prowlarr" = {
      tag = "INDEXER_PROWLARR";
      service = "prowlarr";
    };
    "registry.images.catalog" = {
      tag = "REGISTRY_CATALOG";
      service = "registry";
    };
    "registry.packages.stats" = {
      tag = "REGISTRY_STATS";
      service = "verdaccio";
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
  hostPort = service: portOf (web service);
  portOf =
    app:
    let
      url = app.serviceUrl or null;
      m =
        if url == null then null else builtins.match "http://host[.]containers[.]internal:([0-9]+)/?" url;
    in
    if m == null then null else lib.head m;
  active = builtins.attrNames reads;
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
  # An *arr read: its disk rows keep the box's TV root (reader.rs `library_paths`).
  arrRead =
    lib.intersectLists [
      "sonarr"
      "radarr"
    ] services != [ ];
  bridge = service: if isolated service then "daedalus-modules-${service}" else "daedalus-modules";
  bridges = lib.unique (map bridge bridged);
  allBridges = lib.unique (bridges ++ map dBridge dBridged);
  pairs = builtins.filter isolated bridged;
  on = services != [ ] || dContainer != [ ];
  hostOn = hostServices != [ ] || dHost != [ ];
  hostDir = "/run/daedalus-modules-host";
  hostBinding = "/run/daedalus-modules-host-binding";
  edge = cfg.edgeAdapter;
  inherit (import ../../platform/lib/hardening-lib.nix) hardening;
  serviceKeys = config.sops.secrets.daedalus-service-keys.path;
  # A key file's content: the one key, or a user and password as Basic, or
  # the gateway key minted for it (the gateway's own key file, whose
  # generator it is ordered after).
  keyPrep = name: keyPrepOf (svc name);
  keyPrepOf =
    s:
    let
      inherit (s) keys;
      grep = k: "$(grep -m1 '^${k}=' ${serviceKeys} | cut -d= -f2-)";
      client = config.fleet.services.gatewayClients.${s.gatewayKey};
    in
    if s.gatewayKey != null then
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

  # The declared services, each with its module, name and id
  # (`<module>.<name>`), kept when its module runs here and it can be
  # reached as the table's own are.
  declaredAll = lib.concatLists (
    lib.mapAttrsToList (
      module: d:
      lib.mapAttrsToList (
        name: s:
        s
        // {
          inherit module name;
          id = "${module}.${name}";
          app = if s.app == null then name else s.app;
        }
      ) d.services
    ) cfg.calls
  );
  dWeb = s: config.fleet.webApps.${s.app};
  dIsolated = s: (dWeb s).isolated or false;
  dReachable =
    s:
    config.fleet.modules.${s.module}.enable or false
    && (
      if s.exit then
        exitTenant s.app != null
      else
        config.fleet.webApps ? ${s.app}
        && (
          if s.onHost then
            portOf (dWeb s) != null
          else
            (dWeb s).serviceName != null && (!(dIsolated s) || s.pin != null)
        )
    )
    && (s.keys == [ ] || config.sops.secrets ? daedalus-service-keys);
  declared = builtins.filter dReachable declaredAll;
  dContainer = builtins.filter (s: !s.onHost) declared;
  dHost = builtins.filter (s: s.onHost) declared;
  dBridged = builtins.filter (s: !s.exit) dContainer;
  dKeyed = builtins.filter (s: s.keys != [ ] || s.gatewayKey != null) dContainer;
  dHostKeyed = builtins.filter (s: s.keys != [ ]) dHost;
  dBridge = s: if dIsolated s then "daedalus-modules-${s.app}" else "daedalus-modules";
  dPairs = builtins.filter dIsolated dBridged;
  dAddress =
    s:
    if s.exit then
      (exitTenant s.app).address
    else if s.onHost then
      "127.0.0.1:${portOf (dWeb s)}"
    else
      "${(dWeb s).serviceName}:${toString (dWeb s).port}";
  dKeyUnit = s: "daedalus-modules-${s.module}-${s.name}-key";
  dHostKeyUnit = s: "daedalus-modules-host-${s.module}-${s.name}-key";
  # The table: the reachable services, and the calls that go to one.
  ids = map (s: s.id) declared;
  callsTable = {
    services = lib.listToAttrs (
      map (s: {
        name = s.id;
        value = {
          address = dAddress s;
          on_host = s.onHost;
          inherit (s) auth headers;
        }
        // lib.optionalAttrs (s.published && !s.exit && !s.onHost) { host = (dWeb s).hostname; };
      }) declared
    );
    calls = lib.filterAttrs (_: c: c != { }) (
      lib.mapAttrs (
        module: d:
        lib.mapAttrs (_: c: {
          service = "${module}.${c.service}";
          inherit (c) path inputs fields;
          inherit (c) text;
        }) (lib.filterAttrs (_: c: builtins.elem "${module}.${c.service}" ids) d.calls)
      ) cfg.calls
    );
  };
  callsFile = pkgs.writeText "daedalus-module-calls.json" (builtins.toJSON callsTable);
  # The gateway's read-only clients the declared services name: each once,
  # and none the table above already declares.
  dGatewayKeys = lib.subtractLists (map (name: (svc name).gatewayKey) gatewayKeyed) (
    lib.unique (map (s: s.gatewayKey) (builtins.filter (s: s.gatewayKey != null) dContainer))
  );
  # The slices the modules declare for their pages (`tabs`), by module and
  # `<category>.<tab>`: the file the controller evaluates them from
  # (`DAEDALUS_CONTROLLER_PAGE_DATA`, boards/declared.rs), and what each
  # reads of the settings nix hands the controller.
  pageData = lib.filterAttrs (_: tabs: tabs != { }) (
    lib.mapAttrs (_: d: lib.mapAttrs (_: t: { inherit (t) input data; }) d.tabs) cfg.calls
  );
  pageDataFile = pkgs.writeText "daedalus-page-data.json" (builtins.toJSON pageData);
  isSource = v: builtins.isAttrs v && v != { } && lib.all (lib.hasPrefix "$") (builtins.attrNames v);
  sourceOps = [
    "$env"
    "$imageTag"
    "$imageVersion"
    "$pendingGap"
    "$pendingBuild"
    "$call"
  ];
  # What is wrong with one template, for the assertion below (the
  # controller refuses the same, and fails the tab closed).
  templateErrors =
    module: v:
    if builtins.isList v then
      lib.concatMap (templateErrors module) v
    else if isSource v then
      let
        ops = lib.subtractLists [ "$at" "$inputs" ] (builtins.attrNames v);
        op = lib.head ops;
      in
      if builtins.length ops != 1 || !(builtins.elem op sourceOps) then
        [ "a source names one of ${lib.concatStringsSep ", " sourceOps}: ${builtins.toJSON v}" ]
      else if v ? "$inputs" && op != "$call" then
        [ "`$inputs` belongs to a `$call`: ${builtins.toJSON v}" ]
      else if op == "$call" && !(cfg.calls.${module}.calls ? ${v."$call"}) then
        [ "`$call` names `${v."$call"}`, which ${module} does not declare in its `calls`" ]
      else if
        builtins.elem op [
          "$pendingGap"
          "$pendingBuild"
        ]
      then
        templateErrors module v.${op}
      else
        [ ]
    else if builtins.isAttrs v then
      lib.concatMap (templateErrors module) (builtins.attrValues v)
    else
      [ ];
  envNames =
    v:
    if builtins.isList v then
      lib.concatMap envNames v
    else if isSource v && v ? "$env" then
      [ v."$env" ]
    else if builtins.isAttrs v then
      lib.concatMap envNames (builtins.attrValues v)
    else
      [ ];
  pageEnv =
    let
      boardEnv = lib.foldl' (all: d: all // d.env) { } (lib.attrValues config.fleet.dashboard);
      names = lib.unique (
        lib.concatMap (tabs: lib.concatMap (t: envNames t.data) (builtins.attrValues tabs)) (
          builtins.attrValues pageData
        )
      );
    in
    # The `*_VERSION` values already reach the controller (controller.nix).
    lib.filterAttrs (name: value: value != null && value != "" && !(lib.hasSuffix "_VERSION" name)) (
      lib.getAttrs (builtins.filter (name: boardEnv ? ${name}) names) boardEnv
    );
  # Every page folder this box's UI is built with, the engine's and the
  # host's (module-pages.nix).
  allPages = import ./module-pages.nix { inherit lib config; };
  # Whether the engine ships this under one of its own modules' folders.
  engineShips =
    path:
    lib.any (root: builtins.pathExists (root + "/${path}")) [
      ../../modules
      ../../stacks
    ];
  # The host's pages and slices that would silently take an engine page's
  # place: a page folder under an engine module's id (module-pages.nix lets
  # the host's win), and a slice for a tab an engine page draws (the
  # controller reads a declared slice before the engine's own, boards.rs).
  shadows =
    map (id: "modules/${id}/page") (
      builtins.filter (id: engineShips "${id}/page") (
        builtins.attrNames config.fleet.daedalus.modulePages
      )
    )
    ++ lib.concatLists (
      lib.mapAttrsToList (
        module: tabs:
        map (key: "fleet.daedalus.calls.${module}.tabs.\"${key}\"") (
          builtins.filter (key: engineShips "${module}/page/${key}.page.tsx") (builtins.attrNames tabs)
        )
      ) pageData
    );
  # A slice as code (`page/<key>.data.ts`): nothing runs one, so a
  # page that ships one is refused.
  pageCode = lib.concatLists (
    lib.mapAttrsToList (
      module: dir:
      map (file: "${module}/page/${file}") (
        builtins.filter (lib.hasSuffix ".data.ts") (builtins.attrNames (builtins.readDir dir))
      )
    ) allPages
  );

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
  options.fleet.daedalus.calls = lib.mkOption {
    default = { };
    description = ''
      The calls a module declares for its own page (D19), by module id: the
      services it reads and the GETs it makes of them, which the modules
      reader makes with the key it holds, answering with the declared fields
      alone (agent/queries/src/service/calls.rs says what each field may
      be; the reader refuses to start on a table it does not accept). A page
      asks for one through the controller. Only reads: no
      call writes, and none is made that is not declared here.
    '';
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          services = lib.mkOption {
            default = { };
            description = "The services the module's calls go to, by name.";
            type = lib.types.attrsOf (
              lib.types.submodule {
                options = {
                  app = lib.mkOption {
                    type = lib.types.nullOr lib.types.str;
                    default = null;
                    description = "The web app it is (`fleet.webApps`), or a VPN exit's tenant of that name; default its own name.";
                  };
                  exit = lib.mkOption {
                    type = lib.types.bool;
                    default = false;
                    description = "A tenant of a VPN exit's namespace that names `daedalus-modules` among its readers, dialled over the exit's private link.";
                  };
                  onHost = lib.mkOption {
                    type = lib.types.bool;
                    default = false;
                    description = "On the host's own network (its web app is dialled at `host.containers.internal`): read by the host instance, on the loopback.";
                  };
                  published = lib.mkOption {
                    type = lib.types.bool;
                    default = false;
                    description = "Asked under its published hostname (a service that answers its trusted domains alone).";
                  };
                  pin = lib.mkOption {
                    type = lib.types.nullOr lib.types.str;
                    default = null;
                    description = "An isolated app's pair bridge subnet (a /24 no other bridge uses).";
                  };
                  keys = lib.mkOption {
                    type = lib.types.listOf lib.types.str;
                    default = [ ];
                    description = "Its key: one variable of the dashboard's service keys, or a user and a password (sent as their Basic encoding).";
                  };
                  gatewayKey = lib.mkOption {
                    type = lib.types.nullOr lib.types.str;
                    default = null;
                    description = "Instead of `keys`: a gateway client this reader holds, declared read-only (LiteLLM's `proxy_admin_viewer`, no model).";
                  };
                  auth = lib.mkOption {
                    type = lib.types.attrsOf lib.types.str;
                    default.kind = "none";
                    description = "How the key goes: `kind` none, bearer, basic, header (`name`), template (`name`, `template` with one `{key}`) or form-login (`path`, `user`, `password`, `cookie`).";
                  };
                  headers = lib.mkOption {
                    type = lib.types.attrsOf lib.types.str;
                    default = { };
                    description = "Fixed headers sent beside the key; never one a proxy or a sign-in sets.";
                  };
                };
              }
            );
          };
          calls = lib.mkOption {
            default = { };
            description = "The module's calls, by name.";
            type = lib.types.attrsOf (
              lib.types.submodule {
                options = {
                  service = lib.mkOption {
                    type = lib.types.str;
                    description = "One of this module's services.";
                  };
                  path = lib.mkOption {
                    type = lib.types.str;
                    description = "The GET's path; `{name}` marks an input, each once.";
                  };
                  inputs = lib.mkOption {
                    type = lib.types.attrsOf lib.types.attrs;
                    default = { };
                    description = "Each input's kind: `{ kind = \"int\"; }`, date, token, or `{ kind = \"enum\"; values = [ … ]; }`.";
                  };
                  fields = lib.mkOption {
                    type = lib.types.listOf lib.types.str;
                    default = [ ];
                    description = "JSON pointers into the answer (`*` for every element or member): only what they reach crosses.";
                  };
                  text = lib.mkOption {
                    type = lib.types.nullOr lib.types.ints.positive;
                    default = null;
                    description = "A text answer instead: its first this many bytes cross, and no field.";
                  };
                };
              }
            );
          };
          tabs = lib.mkOption {
            default = { };
            description = ''
              The slices the module's pages answer, by `<category>.<tab>`, as
              data: the controller evaluates each for `tab.read`
              (agent/src/service/web/boards/declared.rs says what each
              source answers). `data` is the slice as JSON, where an object
              whose keys all begin with `$` is a source: `$env` (a value of
              `fleet.dashboard.<id>.env`), `$imageTag`, `$imageVersion`
              (by container), `$pendingGap` and `$pendingBuild` (what the
              feed reader fills over), `$call` (with `$inputs`: one of this
              module's `calls`, made by the modules reader); `$at` beside any
              picks one field. `input` names the controller input that fills
              the slice: while it does, no call is dialled.
            '';
            type = lib.types.attrsOf (
              lib.types.submodule {
                options = {
                  input = lib.mkOption {
                    type = lib.types.nullOr lib.types.str;
                    default = null;
                    description = "The controller input that fills this slice.";
                  };
                  data = lib.mkOption {
                    type = lib.types.attrs;
                    description = "The slice: JSON, its sources as above.";
                  };
                };
              }
            );
          };
        };
      }
    );
  };
  options.fleet.daedalus.callsTable = lib.mkOption {
    type = lib.types.raw;
    internal = true;
    readOnly = true;
    default = callsTable;
    description = ''
      The table the modules reader and the controller read
      (`DAEDALUS_MODULES_CALLS`): the declared services this host can reach,
      with their addresses, and the calls that go to them.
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
      {
        assertions = [
          {
            assertion = pageCode == [ ];
            message = "${lib.concatStringsSep ", " pageCode}: nothing runs a page's data file any more; declare the slice in fleet.daedalus.calls.<module>.tabs.";
          }
          {
            assertion = shadows == [ ];
            message = "${lib.concatStringsSep ", " shadows}: the engine draws this tab for this module, and the host's would silently replace it; give the module another id, or change the engine.";
          }
        ]
        ++ lib.concatLists (
          lib.mapAttrsToList (
            module: tabs:
            lib.mapAttrsToList (key: t: {
              assertion =
                builtins.match "[a-z0-9-]+[.][a-z0-9-]+" key != null && templateErrors module t.data == [ ];
              message = "fleet.daedalus.calls.${module}.tabs.\"${key}\": ${
                if builtins.match "[a-z0-9-]+[.][a-z0-9-]+" key == null then
                  "a tab is named `<category>.<tab>`"
                else
                  lib.concatStringsSep "; " (templateErrors module t.data)
              }";
            }) tabs
          ) pageData
        );
      }
      # The controller evaluates the declared slices (`tab.read`), and reads
      # the env they name, each as DAEDALUS_<name>, quoted as controller.nix
      # quotes the board env.
      (lib.mkIf (pageData != { }) {
        systemd.services.daedalus-controller.serviceConfig.Environment = [
          "DAEDALUS_CONTROLLER_PAGE_DATA=${pageDataFile}"
        ]
        ++ lib.mapAttrsToList (name: value: builtins.toJSON "DAEDALUS_${name}=${value}") pageEnv;
      })
      # The controller reads the table too: which instance serves a call.
      (lib.mkIf (declared != [ ]) {
        systemd.services.daedalus-controller.serviceConfig.Environment = [
          "DAEDALUS_MODULES_CALLS=${callsFile}"
        ]
        ++ lib.optional (dContainer != [ ]) "DAEDALUS_MODULES_SOCKET=${dir}/modules.sock"
        ++ lib.optional (dHost != [ ]) "DAEDALUS_MODULES_HOST_SOCKET=${hostDir}/modules.sock";
      })
      (lib.mkIf on {
        systemd.tmpfiles.rules = [
          "d ${dir} 0770 ${config.fleet.operator.user} ${toString host} -"
        ];
        fleet.internalBridges = allBridges;
        # A declared service read under the table's bridge too keeps the
        # table's pin.
        fleet.bridgeSubnets =
          lib.listToAttrs (
            map (s: {
              name = dBridge s;
              value = config.fleet.allocations.subnet (dBridge s) s.pin;
            }) dPairs
          )
          // lib.genAttrs (map bridge pairs) (
            b: config.fleet.allocations.subnet b (svc (lib.removePrefix "daedalus-modules-" b)).pin
          );
        fleet.isolatedReaders =
          lib.listToAttrs (
            map (s: {
              name = dBridge s;
              value = {
                reader = "daedalus-modules";
                service = (dWeb s).serviceName;
              };
            }) dPairs
          )
          // lib.genAttrs (map bridge pairs) (b: {
            reader = "daedalus-modules";
            service = (web (lib.removePrefix "daedalus-modules-" b)).serviceName;
          });
        # Each service joins after its own memberships: joining recreates it
        # once. A web app read under two ids joins once.
        fleet.networkRuns = lib.mkMerge (
          [ { daedalus-modules.attachments = allBridges; } ]
          ++ map (j: { ${j.run}.attachments = lib.mkAfter [ j.bridge ]; }) (
            lib.unique (
              map (service: {
                run = (web service).serviceName;
                bridge = bridge service;
              }) bridged
              ++ map (s: {
                run = (dWeb s).serviceName;
                bridge = dBridge s;
              }) dBridged
            )
          )
        );
        # The gateway's keys, one per service that reads it: each its
        # service's `client`, read-only.
        fleet.services.gatewayClients = lib.listToAttrs (
          map (name: {
            name = (svc name).gatewayKey;
            value = (svc name).client;
          }) gatewayKeyed
          ++ map (key: {
            name = key;
            value = readOnlyClient;
          }) dGatewayKeys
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
          }
          // lib.optionalAttrs (config.fleet.data ? tv && arrRead) {
            DAEDALUS_STORAGE_TV = config.fleet.data.tv;
          }
          // lib.optionalAttrs (declared != [ ]) { DAEDALUS_MODULES_CALLS = "/run/calls.json"; };
          volumes = [
            "${dir}:/run/queries:rw"
          ]
          ++ lib.optional (keyed != [ ] || dKeyed != [ ]) "${binding}:/run/binding:ro"
          ++ lib.optional (declared != [ ]) "${callsFile}:/run/calls.json:ro";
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
          ++ map (s: {
            ${dKeyUnit s} = mkSecretRender (
              {
                description = "Render ${s.id}'s key for the modules reader";
                prep = keyPrepOf s;
                content = "$KEY";
                gates = [ "podman-daedalus-modules.service" ];
                dir = binding;
                file = "${binding}/${s.id}";
                owner = host;
                group = host;
              }
              // lib.optionalAttrs (s.gatewayKey != null) {
                after = [ "litellm-key-secrets.service" ];
                wants = [ "litellm-key-secrets.service" ];
              }
            );
          }) dKeyed
          ++ [
            {
              podman-daedalus-modules =
                let
                  units =
                    map (name: "daedalus-modules-${name}-key.service") keyed ++ map (s: "${dKeyUnit s}.service") dKeyed;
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
          ++ map (s: {
            ${dHostKeyUnit s} = mkSecretRender {
              description = "Render ${s.id}'s key for the modules reader's host instance";
              prep = keyPrepOf s;
              content = "$KEY";
              gates = [ "daedalus-modules-host.service" ];
              dir = hostBinding;
              file = "${hostBinding}/${s.id}";
              owner = "root";
              group = "root";
            };
          }) dHostKeyed
          ++ [
            {
              daedalus-modules-host =
                let
                  units =
                    map (name: "daedalus-modules-host-${name}-key.service") hostServices
                    ++ map (s: "${dHostKeyUnit s}.service") dHostKeyed;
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
                    LoadCredential =
                      map (name: "${name}:${hostBinding}/${name}") hostServices
                      ++ map (s: "${s.id}:${hostBinding}/${s.id}") dHostKeyed;
                    Environment = [
                      "DAEDALUS_MODULES_PEER_UID=${toString config.fleet.operator.uid}"
                      "DAEDALUS_MODULES_SERVICES=${
                        lib.concatMapStringsSep "," (name: "${name}=127.0.0.1:${hostPort name}") hostServices
                      }"
                    ]
                    ++ lib.optional (dHost != [ ]) "DAEDALUS_MODULES_CALLS=${callsFile}";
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
