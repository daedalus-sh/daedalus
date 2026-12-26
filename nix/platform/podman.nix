# platform/podman.nix — the rootless-podman container runtime.
#
# Exposed:
#   - `_module.args` helpers: mkRootlessContainer (oci-containers
#     decorator applying per-host defaults: podman.user=<the apps' user>,
#     autoStart=true, TZ), hostUid, mkDotenvSecret, mkSecretRender,
#     mkLocalImage, pinnedImage (a catalog module's host-defined image,
#     fleet.images). ALL _module.args live in this one module — a module
#     that defines _module.args cannot itself consume a custom arg
#     (evaluating the args option recurses through the module call).
#     The gluetun family is a by-path library (platform/lib/gluetun-lib.nix)
#     for the same reason: its consumers force it inside a top-level
#     config mkMerge, where a module arg would recurse.
#   - Runtime options: fleet.networkRuns (compiled to fleet.networkPlan), fleet.bridgeSubnets, fleet.internalBridges,
#     fleet.statePaths — plus the machinery they drive: the restart
#     unit override per container, bridge-creation oneshots,
#     state-paths.service, and the 1:1 registry assertion.
#
# The publishing layer (webApps, logStacks and the other registries)
# is declared in platform/publishing-options.nix; monitoredJobs is declared in
# platform/mail, appDatabases in modules/app-db.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.fleet;
  runs = import ./lib/network-runs.nix { inherit lib; };
  placement = import ./lib/exit-placement.nix { inherit lib; } {
    runs = cfg.exitTenants;
    exits = lib.genAttrs (map (v: v.container) (lib.attrValues cfg.vpnEgress)) (_: { });
  };
  plan = runs.resolve cfg.networkRuns;
  memberships = lib.mapAttrs (_: r: r.attachments) cfg.networkPlan;
  net = import ./lib/network-groups.nix { inherit lib; };
  resolved = net.resolve config.virtualisation.oci-containers.containers;

  # Bridge-membership spec parsing lives in fleet-lib (shared with
  # isolation.nix — one parser, no hand-synced mirror).
  inherit (import ./lib/fleet-lib.nix { inherit lib; })
    bridgeOf
    networkFlag
    parsePin
    containerServiceConfig
    ;

  # The recorded places with a disk (places.nix), and those a path is in.
  diskPlaces = lib.concatMap (names: lib.filter (p: p.disk != null) (lib.attrValues names)) (
    lib.attrValues cfg.places
  );
  placesFor = path: lib.filter (p: path == p.at || lib.hasPrefix "${p.at}/" path) diskPlaces;
  disksAreHere =
    name: paths:
    pkgs.writeShellApplication {
      name = "${name}-disks-are-here";
      runtimeInputs = [
        pkgs.coreutils
        pkgs.util-linux
      ];
      text = ''
        PLACES=${
          lib.escapeShellArg (
            lib.concatMapStringsSep "\n" (p: "${p.at}\t${p.disk}") (lib.unique (lib.concatMap placesFor paths))
          )
        }
        ${builtins.readFile ./assets/disk-is-here.sh}
      '';
    };
  # What is on such a disk is only checked, never made.
  madePaths = lib.filterAttrs (path: _: placesFor path == [ ]) cfg.statePaths;

  # Applied to every podman-<name>.service. Without this override
  # oci-containers ships Type=notify + Delegate=true + Restart=always, which
  # doesn't survive rootless + system-unit boundaries (fleet-lib's
  # containerServiceConfig says why Delegate and NotifyAccess are forced).
  #
  # Also emits `RequiresMountsFor` for every absolute host path in the
  # container's volumes — closes the cold-boot race where a container
  # starts before a ZFS dataset mounts, silently bind-mounting the
  # unmounted underlay (empty dir), then the dataset mounts on top
  # and the container writes into an orphan inode. Silent data loss.
  # systemd resolves each path to its nearest mount, so paths on the
  # root filesystem cost nothing.
  mkContainerOverride =
    name: nets:
    let
      container = config.virtualisation.oci-containers.containers.${name} or { };
      volumes = container.volumes or [ ];
      # Volume strings: "host:container[:opts]" → first segment is host path.
      hostPaths = map (v: lib.head (lib.splitString ":" v)) volumes;
      mountPaths = lib.unique (lib.filter (lib.hasPrefix "/") hostPaths);
      onDisk = lib.filter (p: placesFor p != [ ]) mountPaths;
      # Without one of its disks the app waits: it tries again until it is there.
      waits = onDisk != [ ];
      always = lib.subtractLists onDisk mountPaths;
      bridgeUnits = map (b: "podman-network-${b}-net.service") (lib.unique (map bridgeOf nets));
    in
    {
      serviceConfig = containerServiceConfig;
      # StartLimit* and RequiresMountsFor are [Unit] keys; systemd drops
      # them silently from [Service], turning the guards above into no-ops.
      unitConfig = {
        # systemd default (5 in 10s) trips first-boot races where
        # app-db tenants wait on pg. 20 retries x 15s = 5 min of retry
        # headroom inside the 10-min window; slow paths converge.
        StartLimitBurst = 20;
        StartLimitIntervalSec = if waits then 0 else 600;
      }
      // lib.optionalAttrs (always != [ ]) {
        RequiresMountsFor = always;
      }
      // lib.optionalAttrs waits {
        WantsMountsFor = onDisk;
      };
      preStart = lib.mkIf waits (lib.mkBefore (lib.getExe (disksAreHere name onDisk)));
    }
    // {
      # The apps' user manager (`fleet.appsUser.userService`) in
      # after/wants: at shutdown systemd stops each container BEFORE that
      # manager and its runtime dir tear down. Without it, `podman stop` finds the rootless runtime gone
      # ("RunRoot not writable" → crun not found), the stop fails, and the
      # container is cgroup-killed — dirty DB shutdowns / WAL recovery next
      # boot (app-db pg is stopped last, so it is the most exposed).
      after = bridgeUnits ++ [
        "state-paths.service"
        cfg.appsUser.userService
      ];
      wants = bridgeUnits ++ [
        "state-paths.service"
        cfg.appsUser.userService
      ];
    };

  # The apps' subordinate id range, set explicitly below rather than
  # left to NixOS's allocator: every uid this tree writes to disk is derived
  # from its start.
  subIdStart = 100000;
  subIdCount = 65536;

  # Container-UID -> host-UID under the apps' subuid range for uids
  # >= 1: www-data 33 -> 100032, linuxserver abc 911 -> 100910. NOT for
  # uid 0 (container root is the apps' user itself, outside the subuid
  # range). Exposed via _module.args below.
  hostUid = containerUid: subIdStart - 1 + containerUid;

  # Shared shell for "run rootless podman at boot" oneshots
  # (bridge creation, local image builds): ordered after the
  # podman-rootless-ready gate (the userns exists, see below), linger
  # ordering so the user's runtime dir exists, /run/wrappers on PATH (newuidmap
  # is a setuid wrapper only there, and the store-only default PATH
  # cannot see it), oneshot + retry. `needsNetwork = false` for work
  # that only writes local state (a network-online edge would delay
  # boot and add a spurious failure dependency).
  mkRootlessOneshot =
    {
      description,
      execStart,
      needsNetwork ? true,
      needsDns ? false,
      before ? [ ],
      wantedBy ? [ "multi-user.target" ],
      # Further units the work needs up first (after= + wants=).
      after ? [ ],
    }:
    let
      # network-online.target means the link is up, NOT that DNS answers.
      # pi-hole is this box's only resolver and is Type=simple (its unit
      # goes active before it serves), so work that resolves a hostname
      # at boot must also gate on pihole-ready.service — the oneshot that
      # blocks until FTL actually answers queries. Without it a build that
      # pulls its FROM base races and fails with "no such host".
      netEdges =
        lib.optional needsNetwork "network-online.target" ++ lib.optional needsDns "pihole-ready.service";
    in
    {
      inherit description before wantedBy;
      after = [
        "podman-rootless-ready.service"
        "linger-users.service"
      ]
      ++ netEdges
      ++ after;
      wants = [
        "podman-rootless-ready.service"
        "linger-users.service"
      ]
      ++ netEdges
      ++ after;
      path = [ "/run/wrappers" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        User = cfg.appsUser.user;
        Group = cfg.appsUser.group;
        Environment = "XDG_RUNTIME_DIR=${cfg.appsUser.runtimeDir}";
        Restart = "on-failure";
        RestartSec = "1s";
        ExecStart = execStart;
      };
    };

  # Idempotent — `--ignore` returns 0 if the network already exists,
  # so this can re-run on every rebuild without churn. NOTE: `--ignore`
  # also means a changed `bridgeSubnets` pin does NOT renumber an
  # existing bridge — that needs a manual `podman network rm` while its
  # members are stopped.
  mkBridgeUnit =
    net:
    mkRootlessOneshot {
      description = "Create the ${net}-net podman bridge";
      # `podman network create` only writes local config.
      needsNetwork = false;
      execStart = "${pkgs.podman}/bin/podman network create --ignore${
        lib.optionalString (cfg.bridgeSubnets ? ${net}) " --subnet ${cfg.bridgeSubnets.${net}}"
      }${lib.optionalString (lib.elem net cfg.internalBridges) " --internal"} ${net}-net";
    };

  distinctBridges = lib.unique (map bridgeOf (lib.concatLists (lib.attrValues memberships)));

  # Body of _module.args.mkRootlessContainer — bound in the let so
  # in-file helpers can compose with it.
  mkRootlessContainer =
    args:
    let
      nnp = args.noNewPrivileges or true;
      owner = args.join or null;
      cleanArgs = removeAttrs args [
        "noNewPrivileges"
        "beforeJoin"
      ];
      secOpts = lib.optional nnp "--security-opt=no-new-privileges:true";
    in
    {
      autoStart = true;
    }
    // cleanArgs
    // {
      # Deep-merged (not `// cleanArgs`-overridable as a whole): a stack
      # passing its own `podman = { ... }` must not silently drop
      # `user = <the apps' user>` and turn the container rootful.
      podman = {
        inherit (cfg.appsUser) user;
      }
      // (cleanArgs.podman or { });
      environment = {
        TZ = config.time.timeZone;
      }
      // (cleanArgs.environment or { });
      # Preserve Podman argument order on existing units.
      extraOptions =
        secOpts
        ++ (args.beforeJoin or [ ])
        ++ lib.optional (net.host args) "--network=host"
        ++ lib.optional ((args.networkVariant or "ordinary") == "offline") "--network=none"
        ++ lib.optional (owner != null) (net.flag owner)
        ++ (cleanArgs.extraOptions or [ ]);
    }
    // lib.optionalAttrs (owner != null) {
      dependsOn = [ owner ] ++ (cleanArgs.dependsOn or [ ]);
    };

in
{
  imports = [
    ./workload-policy.nix
    (import ./lib/bridge-audit.nix {
      inherit
        lib
        pkgs
        config
        distinctBridges
        memberships
        bridgeOf
        ;
    })
  ];
  options.virtualisation.oci-containers.containers = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          networkVariant = lib.mkOption {
            type = lib.types.enum [
              "ordinary"
              "offline"
              "hostDiscovery"
              "hostMetrics"
              "preserveClientAddress"
            ];
            default = "ordinary";
            description = "Declare offline mode, host networking or a dedicated pasta namespace.";
          };
          namespaceKind = lib.mkOption {
            type = lib.types.nullOr (
              lib.types.enum [
                "vpn"
                "pod"
              ]
            );
            default = null;
            description = "Kind of shared network namespace owned by this container.";
          };
          join = lib.mkOption {
            type = lib.types.nullOr lib.types.nonEmptyStr;
            default = null;
            description = "Container ID of the network namespace owner. Set through mkRootlessContainer.";
          };
        };
      }
    );
  };

  options.fleet = {
    networkLedger = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default =
        let
          file = "${cfg.site.source}/network.json";
        in
        if builtins.pathExists file then file else null;
      defaultText = lib.literalMD "the site's `network.json`, if it exists";
      description = "The network reservation ledger the allocations read: the site's network.json. A test host names a fixture.";
    };
    allocations = lib.mkOption {
      readOnly = true;
      type = lib.types.raw;
      description = "Validated network reservations. An ID the ledger does not hold keeps the catalog's value; a VPN exit, its peers and its listeners exist only in a ledger.";
      default =
        if cfg.networkLedger != null then
          (import ./lib/allocations.nix { inherit lib; }).read (builtins.readFile cfg.networkLedger)
        else
          let
            ledgerOnly = id: throw "allocations.${id}: this host has no site/network.json; reserve it there";
          in
          {
            hostPort =
              _: _: fallback:
              fallback;
            subnet = _: fallback: fallback;
            tcp = ledgerOnly;
            peer = bridge: id: ledgerOnly "${bridge}.${id}";
          };
    };
    exitTenants = lib.mkOption {
      description = "VPN tenant defaults and explicitly interchangeable owners. Keep published or peer-dependent runs pinned.";
      default = { };
      type = lib.types.attrsOf (
        lib.types.submodule (
          { config, ... }: {
            options = {
              app = lib.mkOption {
                type = lib.types.nullOr lib.types.str;
                default = null;
              };
              exit = lib.mkOption { type = lib.types.str; };
              tcpListeners = lib.mkOption {
                type = lib.types.listOf lib.types.port;
                default = [ ];
                description = "TCP ports bound inside the selected VPN namespace, independent of host publications.";
              };
              eligible = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ config.exit ];
              };
            };
          }
        )
      );
    };
    exitPlacement = lib.mkOption {
      description = "Effective VPN tenant assignments after app and per-run overrides.";
      type = lib.types.raw;
      readOnly = true;
      default = placement.resolve (
        removeAttrs (cfg.allocations.overrides or { }) [
          "http"
          "proxies"
        ]
      );
    };
    previewExitPlacement = lib.mkOption {
      description = "Compare current exit choices with a proposed replacement overrides object.";
      type = lib.types.raw;
      readOnly = true;
      default = placement.preview (
        removeAttrs (cfg.allocations.overrides or { }) [
          "http"
          "proxies"
        ]
      );
    };
    networkGroups = lib.mkOption {
      readOnly = true;
      type = lib.types.attrsOf (
        lib.types.submodule {
          options = {
            owner = lib.mkOption { type = lib.types.str; };
            kind = lib.mkOption {
              type = lib.types.enum [
                "vpn"
                "pod"
              ];
            };
            tenants = lib.mkOption { type = lib.types.listOf lib.types.str; };
          };
        }
      );
      default = resolved.groups;
      description = "Shared network namespaces by owner, with stable tenant ordering.";
    };

    stateRoot = lib.mkOption {
      type = lib.types.str;
      default = if cfg.appsUser.separate then "/var/lib/daedalus" else "${cfg.operator.home}/selfhost";
      defaultText = lib.literalExpression ''if config.fleet.appsUser.separate then "/var/lib/daedalus" else "''${config.fleet.operator.home}/selfhost"'';
      description = ''
        The one host tree for container state — on this design a dataset of
        its own: small recordsize, frequent+hourly+daily snapshots, mirrored
        to a second pool (`fleet.zfs.datasets`, `fleet.backup.replications`).
        Interpolate this instead of restating the literal.

        Layout convention — grouped stacks nest one level:
          <stateRoot>/ai/<service>     litellm, open-webui, the model
                                       server's log shipper
          <stateRoot>/apps/<app>       the apps platform (data/, and
                                       app-adjacent state like argus's
                                       gluetun/ or daedalus's apply/)
          <stateRoot>/books/<service>  calibre-web, shelfmark
          <stateRoot>/tv/<service>     the media fleet, incl. its
                                       janitors (cleanuparr, janitorr,
                                       recyclarr, seerr)
        Everything else is <stateRoot>/<stack>. A new stack that serves
        an existing group joins the group's directory, not the root.
      '';
    };

    networkRuns = lib.mkOption {
      inherit (runs) type;
      default = { };
      description = "Network declarations keyed by local OCI run ID.";
    };
    networkPlan = lib.mkOption {
      readOnly = true;
      type = lib.types.lazyAttrsOf lib.types.raw;
      default = lib.mapAttrs (
        id: record:
        let
          run = net.attach resolved.groups config.virtualisation.oci-containers.containers id record;
        in
        run
        // lib.optionalAttrs (cfg.allocations ? overrides.proxies.${id}) {
          forwardProxy = cfg.allocations.overrides.proxies.${id};
        }
        // lib.optionalAttrs (cfg.workloadPolicies ? ${id}) {
          outbound = { inherit (cfg.workloadPolicies.${id}) kind destinations; };
        }
      ) plan.records;
      description = "Effective namespace, publications, VPN exit, ordered attachments and local peers used by the runtime.";
    };
    statePaths = lib.mkOption {
      type = lib.types.attrsOf (
        lib.types.submodule (_: {
          options = {
            uid = lib.mkOption {
              type = lib.types.int;
              default = 0;
              description = ''
                CONTAINER uid that owns the path (0 = container root =
                `fleet.appsUser` on the host; N >= 1 maps to host 99999+N via
                the subuid range). Declaring the container-side id keeps
                the 70-vs-105 postgres class of trap visible: the value
                here must match what the image actually runs as.
              '';
            };
            gid = lib.mkOption {
              type = lib.types.nullOr lib.types.int;
              default = null;
              description = "CONTAINER gid (same mapping; 0 = users). Default: same as uid.";
            };
            owner = lib.mkOption {
              type = lib.types.enum [
                "apps"
                "operator"
              ];
              default = "apps";
              description = ''
                Who `uid = 0` is. `operator`: the path is the control plane's
                or a person's and no container's, so an app that breaks out
                cannot change it.
              '';
            };
            mode = lib.mkOption {
              type = lib.types.str;
              default = "0755";
            };
            type = lib.mkOption {
              type = lib.types.enum [
                "d"
                "f"
              ];
              default = "d";
              description = "tmpfiles entry type: directory or (empty-if-missing) file.";
            };
          };
        })
      );
      default = { };
      description = ''
        Host paths a container binds for persistent state, keyed by
        absolute path and declared with their CONTAINER-side ownership.
        Applied by the root `state-paths.service` oneshot with the
        subuid mapping — the single convention for pre-creating
        bind-mount sources so a fresh restore (repo clone + rebuild)
        starts every container with correctly-owned dirs instead of
        podman-created root ones. Ownership and mode are re-enforced
        (non-recursively) at boot, so a wrong uid here actively breaks
        the app: match the image.
      '';
      example = lib.literalExpression ''
        {
          "${config.fleet.stateRoot}/grocy/config" = { uid = 911; };
          "${config.fleet.stateRoot}/app-db/postgres" = { uid = 70; mode = "0700"; };
        }
      '';
    };

    images = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      default = { };
      description = ''
        CONTAINER name → the full image reference an engine module runs it
        from, `<registry>/<repo>:<tag>@sha256:<digest>`. DEFINED BY THE HOST,
        for every container of every engine module it switches on; read by the
        module through the `pinnedImage` module argument, which fails
        evaluation naming the missing key. A module that BUILDS its image
        reads each base the same way, keyed by the base's `fleet.manualPins`
        id (mkLocalImage's `pins`: the image name, or `<name>-<arg>`) — so
        that base's Updates row can say it is pinned here and move it.

        Set pins in site/images.lock.json under images, keyed by container
        or base ID. Each entry contains repository, tag and digest. The
        update verb edits the matching entry as one atomic file write.
        Pins defined only in Nix must be updated manually.
      '';
      example = lib.literalExpression ''
        {
          stirling-pdf = "docker.io/stirlingtools/stirling-pdf:2.14.3@sha256:<digest>";
        }
      '';
    };

    bridgeSubnets = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      default = { };
      description = ''
        Optional subnet pin per bridge (short name -> CIDR), passed as
        `--subnet` when the bridge is created. Pin a bridge when
        something references its addresses (e.g. TRUSTED_PROXIES
        derives from `bridgeSubnets.traefik`) so podman can't renumber
        it on a fresh install. The owning stack declares its own pin.
      '';
      example = lib.literalExpression ''
        {
          traefik = "10.89.7.0/24";
        }
      '';
    };

    internalBridges = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = ''
        Bridges (short names) created `--internal`: no gateway, so no
        default route on the members' side of them. A container that joins
        one for a single peer's sake keeps its default route, and so its
        egress, on its other bridges; name resolution between the members
        still works. Like `bridgeSubnets`, read at creation: an existing
        bridge is not changed.
      '';
      example = [ "wg-easy-api" ];
    };

    podman.hostAlias = lib.mkOption {
      type = lib.types.str;
      default = "169.254.1.2";
      readOnly = true;
      description = ''
        The host as seen from inside a rootless network namespace: podman
        starts pasta with `--map-guest-addr` on this address, and
        `host.containers.internal` resolves to it. pasta copies the host's
        own LAN address INTO the namespace, so in there the LAN address is
        the namespace itself; this is the address that reaches the host.
        The one copy for everything that must spell it as an address rather
        than the name: a DNAT target, a kill-switch hole.
      '';
    };

    # The gluetun family's two image pins. Declared here because
    # platform/lib/gluetun-lib.nix is a by-path library, not a module, and
    # cannot declare options; DEFINED by the host-side stack that owns the
    # first tunnel. The host can bind these to
    # shared entries in its image lock.
    gluetun = {
      image = lib.mkOption {
        type = lib.types.str;
        example = "docker.io/qmcgaw/gluetun:latest@sha256:<digest>";
        description = "Digest-pinned image every gluetun instance (`mkGluetunInstance`) runs. One literal: moving it moves every tunnel.";
      };
      exporterImage = lib.mkOption {
        type = lib.types.str;
        example = "ghcr.io/thecfu/gluetun-exporter:latest@sha256:<digest>";
        description = "Digest-pinned image of the per-instance metrics exporter (`mkGluetunExporter`).";
      };
    };

  };

  config = {
    # The range hostUid maps into. Explicit, so a host whose apps' user is not
    # the first auto-allocated normal user still gets the same mapping.
    users.users =
      let
        range = start: {
          subUidRanges = [
            {
              startUid = start;
              count = subIdCount;
            }
          ];
          subGidRanges = [
            {
              startGid = start;
              count = subIdCount;
            }
          ];
        };
      in
      {
        ${cfg.appsUser.user} = range subIdStart;
      }
      # The next range is the person's, for containers they start by hand.
      # Named, because NixOS would hand out the first one again.
      // lib.optionalAttrs cfg.appsUser.separate {
        ${cfg.operator.user} = range (subIdStart + subIdCount);
      };

    # Container runtime for the whole fleet: rootless podman as fleet.appsUser
    # (subuid 100000:65536). dockerCompat installs a `docker` shim.
    virtualisation.podman = {
      enable = true;
      dockerCompat = true;
    };
    virtualisation.oci-containers.backend = "podman";

    # Decorator exposed to per-stack modules:
    #   virtualisation.oci-containers.containers.foo = mkRootlessContainer { ... };
    #
    # Injects `--security-opt=no-new-privileges:true` fleet-wide: once set,
    # no process in the container can gain privileges via a setuid/setgid
    # binary or file capabilities on execve. It does NOT strip already-granted
    # capabilities (--cap-add NET_ADMIN etc. still work), so the VPN/wireguard
    # stacks keep functioning. Opt out per-container with
    # `noNewPrivileges = false` (the key is stripped before reaching
    # oci-containers) for the rare image that legitimately needs to escalate.
    _module.args.mkRootlessContainer = mkRootlessContainer;

    # A locally built image and its build oneshot (lib/local-image-lib.nix).
    _module.args.mkLocalImage = import ./lib/local-image-lib.nix {
      inherit
        lib
        pkgs
        mkRootlessOneshot
        parsePin
        ;
    };

    # See the let-binding's doc; state-paths below uses the same mapping.
    _module.args.hostUid = hostUid;

    # The host-defined image of an engine module's container (fleet.images).
    # `upstream` is the repository the module was written against — the
    # mechanism half of a pin, named only so the error can say what to pin.
    _module.args.pinnedImage =
      name: upstream:
      cfg.images.${name} or (throw ''
        fleet.images.${name} is not defined. An engine module runs (or builds on) the
        image "${name}" and the host pins it — in your configuration:
          fleet.images.${name} = "${upstream}:<tag>@sha256:<digest>";
      '');

    # Standard encrypted dotenv from site/vault/modules/<id>/, decrypted
    # to /run/secrets/<name> and owned by the apps' user so
    # rootless podman reads it pre-userns-remap.
    #   sops.secrets."foo-env" = mkDotenvSecret (config.fleet.site.moduleVault + "/foo/env.sops");
    _module.args.mkDotenvSecret = sopsFile: {
      inherit sopsFile;
      format = "dotenv";
      key = "";
      owner = cfg.appsUser.user;
    };

    # A oneshot that renders a small file from an already-decrypted secret
    # before its consumers start (lib/secret-render-lib.nix says how).
    _module.args.mkSecretRender = import ./lib/secret-render-lib.nix {
      inherit lib pkgs;
      inherit (cfg) appsUser;
    };

    # systemd overrides + bridge units generated from the registry.
    # Per-stack `systemd.services.<X>` additions merge with these.
    systemd.services =
      (lib.mapAttrs' (
        name: nets: lib.nameValuePair "podman-${name}" (mkContainerOverride name nets)
      ) memberships)
      // (lib.listToAttrs (
        map (net: lib.nameValuePair "podman-network-${net}-net" (mkBridgeUnit net)) distinctBridges
      ))
      // {
        # The rootless userns is created ONCE, here, before any other
        # rootless podman runs. Rootless podman anchors its user's user
        # namespace in a "pause" process; the first podman command of a
        # boot creates it and every later one joins it. At boot the user
        # manager comes up and, in the same second, every bridge oneshot,
        # image build and container unit invokes podman, and podman calls
        # racing there each spawn their own pause process: the containers
        # then run in a namespace missing the subgid range ("Additional
        # gid=N is not present in the user namespace", s6 "unable to set
        # supplementary group list"), and once the storage holds layer temp
        # dirs owned by mapped uids every podman call fails with "error
        # removing stale temp dir: permission denied".
        #
        # `podman unshare true` is the cheapest command that creates
        # the pause process, and it does so from a single unit, so
        # there is nothing to race.
        #
        # A pause process is only good if podman could move it into
        # its own `podman-pause-<id>.scope` under the user manager.
        # That needs the user's session bus, which exists only once
        # the user manager is up; a podman run before that leaves a pause in its caller's cgroup, which dies with
        # the caller, and whoever runs next creates another one. So
        # "ready" is checked, not assumed: the pid in the file must be
        # alive AND in a podman-pause scope. Anything else is discarded
        # with `podman system migrate` (which stops the pause process,
        # and nothing is running yet at boot) and created again. A
        # failure retries; on a switch with a healthy pause the check
        # passes and nothing is touched.
        #
        # Ordering is `before` + `wantedBy` from THIS side so the
        # container units' own files do not change (a changed unit file
        # is a fleet-wide container restart on switch). The
        # mkRootlessOneshot units order after it from their side, and
        # so must any other unit that runs rootless podman at boot
        # (stacks/daedalus does).
        podman-rootless-ready = {
          description = "Create ${cfg.appsUser.user}'s rootless podman user namespace before anything joins it";
          wantedBy = [ "multi-user.target" ];
          after = [
            "linger-users.service"
            cfg.appsUser.userService
          ];
          wants = [
            "linger-users.service"
            cfg.appsUser.userService
          ];
          before = map (name: "podman-${name}.service") (lib.attrNames memberships);
          path = [ "/run/wrappers" ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            User = cfg.appsUser.user;
            Group = cfg.appsUser.group;
            Environment = "XDG_RUNTIME_DIR=${cfg.appsUser.runtimeDir}";
            Restart = "on-failure";
            RestartSec = "2s";
          };
          script = ''
            set -eu
            pidfile="$XDG_RUNTIME_DIR/libpod/tmp/pause.pid"
            healthy() {
              [ -s "$pidfile" ] || return 1
              pid=$(cat "$pidfile")
              [ -d "/proc/$pid" ] || return 1
              grep -q "podman-pause-" "/proc/$pid/cgroup"
            }
            if ! healthy; then
              ${pkgs.podman}/bin/podman system migrate || true
              ${pkgs.podman}/bin/podman unshare true
            fi
            healthy
          '';
        };

        # linger-users is nixpkgs's oneshot (RemainAfterExit=no) and
        # every rootless unit above `wants` it, so a boot pulls it in
        # ~90 times inside a second. systemd's default start limit is 5
        # in 10s: the unit goes start-limit-hit and stays "failed" while
        # the whole fleet keeps re-triggering it. Once it has run, a re-run is a no-op, so make
        # the first success stick.
        linger-users.serviceConfig.RemainAfterExit = true;

        # statePaths → a root oneshot (subuid-mapped). NOT tmpfiles:
        # systemd-tmpfiles refuses to descend from the operator-owned
        # /home prefix into differently-owned children ("unsafe path
        # transition") and silently skips every rule under /home.
        # Sorted paths create declared parents before children; missing
        # UNdeclared parents are created operator-owned first (the
        # fresh-restore path — existing directories are never re-owned).
        # Ownership and mode are enforced non-recursively at boot and
        # whenever the declaration changes. Every podman-<name> unit
        # orders after this via mkContainerOverride.
        #
        # Failure semantics: one bad entry logs and continues (the other
        # entries still apply), then the unit fails at the end — loud via
        # monitoredJobs email + the failed-units alert. Containers deliberately
        # only `wants` this unit: `requires` would propagate every
        # state-paths restart (any declaration change) into a fleet-wide
        # container restart.
        state-paths = {
          description = "Create and own declared container state paths";
          wantedBy = [ "multi-user.target" ];
          unitConfig.RequiresMountsFor = lib.attrNames madePaths;
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
          };
          script = ''
            fail=0
            # Create missing parents operator-owned; never re-own an
            # existing directory ([ -d ] walk stops at the first one).
            ensure_parents() {
              local missing=() parent i
              parent=$(dirname "$1")
              while [ ! -d "$parent" ]; do
                missing+=("$parent")
                parent=$(dirname "$parent")
              done
              for ((i = ''${#missing[@]} - 1; i >= 0; i--)); do
                install -d -o ${cfg.operator.user} -g ${cfg.operator.group} "''${missing[$i]}"
              done
            }
          ''
          + lib.concatMapStrings (
            path:
            let
              d = cfg.statePaths.${path};
              mapId = id: name: if id == 0 then name else toString (hostUid id);
              root = if d.owner == "operator" then cfg.operator.user else cfg.appsUser.user;
              owner = "${mapId d.uid root}:${mapId (if d.gid != null then d.gid else d.uid) cfg.appsUser.group}";
              p = lib.escapeShellArg path;
            in
            ''
              { ensure_parents ${p} \
                && ${if d.type == "d" then "mkdir -p ${p}" else "[ -e ${p} ] || : > ${p}"} \
                && chown ${owner} ${p} && chmod ${d.mode} ${p}; } \
                || { echo "state-paths: failed to apply ${p}" >&2; fail=1; }
            ''
          ) (lib.sort lib.lessThan (lib.attrNames madePaths))
          + ''exit "$fail"'';
        };
      };

    # A broken state-paths run means containers may start against
    # wrongly-owned dirs — make that loud.
    fleet.monitoredJobs.state-paths = { };

    # Bridge membership → --network flags, injected from the registry.
    # List options merge, so these compose with each stack's own
    # extraOptions. The decorator supplies host and join flags.
    virtualisation.oci-containers.containers = lib.mapAttrs (_: nets: {
      extraOptions = map networkFlag nets;
    }) (lib.filterAttrs (_: nets: nets != [ ]) memberships);

    # The registry and the container set must stay 1:1 — a stale
    # registry key with `[ ]` would otherwise emit an inert ghost
    # unit, and an unregistered container would silently miss the
    # oneshot override, mount ordering, and state-paths edge.
    assertions =
      builtins.seq cfg.allocations resolved.assertions
      ++ lib.mapAttrsToList (id: selection: {
        assertion =
          (cfg.networkPlan.${id}.outbound.exit or null) == selection.exit
          && (
            lib.length (lib.unique selection.eligible) <= 1
            || lib.all (
              exit: lib.any (v: v.container == exit && v.runtimeDrain) (lib.attrValues cfg.vpnEgress)
            ) selection.eligible
          );
        message = "VPN tenant ${id} must join its selected owner and all interchangeable owners must support stable drain.";
      }) cfg.exitPlacement
      ++ plan.assertions
      ++ lib.mapAttrsToList (id: r: {
        assertion =
          r.observeOutbound == null
          || (
            config.fleet.modules.monitoring.enable
            && builtins.match "[a-zA-Z0-9_][a-zA-Z0-9_.-]*" id != null
            && r.namespace.kind == "own"
            && r.owns == null
            && lib.length r.attachments == 1
          );
        message = "network run ${id}: outbound observation requires monitoring, an independent namespace and exactly one bridge";
      }) cfg.networkPlan
      ++ net.validateModes memberships config.virtualisation.oci-containers.containers
      ++ net.validateExits resolved.groups config.virtualisation.oci-containers.containers cfg.vpnEgress
      ++ [
        (
          let
            registered = lib.attrNames memberships;
            declared = lib.attrNames config.virtualisation.oci-containers.containers;
            ghostKeys = lib.subtractLists declared registered;
            unregistered = lib.subtractLists registered declared;
          in
          {
            assertion = ghostKeys == [ ] && unregistered == [ ];
            message = ''
              fleet.networkRuns and oci-containers must stay 1:1.
              Registered without a container: [${toString ghostKeys}].
              Container without a registry entry: [${toString unregistered}]
              — add `fleet.networkRuns.<name>.attachments` (`[ ]` = pasta).
            '';
          }
        )
      ];
  };
}
