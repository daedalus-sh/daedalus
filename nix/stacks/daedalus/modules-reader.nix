# The modules reader (agent/edge/src/modules.rs): the tabs of the catalog's
# leaf modules — Health › Pantry (Grocy), Home › Tools (Stirling-PDF),
# Media › Downloaders (MeTube) — read from each service's own API, by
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
  # Each input: its tag, the service it reads (reader.rs `Service::id`), the
  # module that runs it, its web app (where its container and port are) and
  # the dashboard service key it is read with (null: none).
  reads = {
    "health.pantry.grocy" = {
      tag = "PANTRY_GROCY";
      service = "grocy";
      module = "grocy";
      key = "GROCY_API_KEY";
    };
    "home.tools.stirling" = {
      tag = "TOOLS_STIRLING";
      service = "stirling-pdf";
      module = "stirling-pdf";
      key = null;
    };
    "media.downloaders.metube" = {
      tag = "DOWNLOADS_METUBE";
      service = "metube";
      module = "metube";
      key = null;
    };
  };
  # The pair bridge of each isolated service: guarded with its subnet
  # (platform/isolation.nix `isolatedReaders`), so pinned; a host whose
  # bridge predates the pin names the one it has (site/network.json,
  # allocations.<bridge>).
  pins = {
    grocy = "10.89.246.0/24";
  };
  web = service: config.fleet.webApps.${service};
  isolated = service: (web service).isolated or false;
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
      r = reads.${input};
    in
    (config.fleet.modules.${r.module}.enable or false)
    && config.fleet.webApps ? ${r.service}
    && (web r.service).serviceName != null
    && (!(isolated r.service) || pins ? ${r.service})
    && (r.key == null || config.sops.secrets ? daedalus-service-keys);
  read = builtins.filter reachable active;
  services = lib.unique (map (input: reads.${input}.service) read);
  keyed = lib.unique (
    map (input: reads.${input}) (builtins.filter (input: reads.${input}.key != null) read)
  );
  bridge = service: if isolated service then "daedalus-modules-${service}" else "daedalus-modules";
  bridges = lib.unique (map bridge services);
  pairs = builtins.filter isolated services;
  on = read != [ ];
  edge = cfg.edgeAdapter;
  serviceKeys = config.sops.secrets.daedalus-service-keys.path;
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
      `imageStream` and `options`, the podman options given a health check.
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
          input: if reachable input then "${dir}/modules.sock" else "disabled"
        );
      }
      (lib.mkIf on {
        systemd.tmpfiles.rules = [
          "d ${dir} 0770 ${config.fleet.operator.user} ${toString host} -"
        ];
        fleet.internalBridges = bridges;
        fleet.bridgeSubnets = lib.genAttrs (map bridge pairs) (
          b: config.fleet.allocations.subnet b pins.${lib.removePrefix "daedalus-modules-" b}
        );
        fleet.isolatedReaders = lib.genAttrs (map bridge pairs) (b: {
          reader = "daedalus-modules";
          service = (web (lib.removePrefix "daedalus-modules-" b)).serviceName;
        });
        # Each service joins after its own memberships: joining recreates it once.
        fleet.networkRuns = lib.mkMerge (
          [ { daedalus-modules.attachments = bridges; } ]
          ++ map (service: {
            ${(web service).serviceName}.attachments = lib.mkAfter [ (bridge service) ];
          }) services
        );
        virtualisation.oci-containers.containers.daedalus-modules = mkRootlessContainer {
          user = "${toString uid}:${toString uid}";
          inherit (edge) image imageStream;
          cmd = [ "--modules-reader" ];
          environment = {
            # The controller, as this container's user namespace sees it.
            DAEDALUS_MODULES_PEER_UID = "0";
            DAEDALUS_MODULES_SERVICES = lib.concatMapStringsSep "," (
              service: "${service}=${(web service).serviceName}:${toString (web service).port}"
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
          map (r: {
            "daedalus-modules-${r.service}-key" = mkSecretRender {
              description = "Render ${r.service}'s key for the modules reader";
              prep = ''
                KEY=$(grep -m1 '^${r.key}=' ${serviceKeys} | cut -d= -f2-)
              '';
              content = "$KEY";
              gates = [ "podman-daedalus-modules.service" ];
              dir = binding;
              file = "${binding}/${r.service}";
              owner = host;
              group = host;
            };
          }) keyed
          ++ [
            {
              podman-daedalus-modules =
                let
                  units = map (r: "daedalus-modules-${r.service}-key.service") keyed;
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
    ]
  );
}
