# daedalus — the box's own control plane: its switch and options, the web app
# and the database it keeps, and the assertions about the names it answers on.
# What runs is the controller (controller.nix), one Rust process that serves
# the browser's static files and every operation, behind the one ingress
# adapter (`daedalus-edge`). No container runs Node, and no image is built for
# it: the browser files are a store path (nix/pkgs/controller-assets.nix),
# built with the system from the engine rev the configuration locks and the
# pages of the modules this box has, and the controller is given that path.

{
  config,
  lib,
  pkgs,
  ...
}:

let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    workspaceIconsDir
    boardsDir
    at
    haveGithubApp
    ;

  # The VPN egress registry, as the dashboard consumes it. Nix knows things
  # about these tunnels that no API can answer — when the key expires, what
  # the tunnel is for, where the renewal runbook lives — and this is the one
  # place those cross the boundary.
  vpnEgress = lib.mapAttrsToList (
    _: v:
    removeAttrs v [
      "bridged"
      "databaseLink"
      "bucketLink"
      "runtimeDrain"
      "proxyPorts"
      "controlPort"
    ]
    // lib.optionalAttrs (v.controlPort != null) { inherit (v) controlPort; }
    // {
      inherit (config.fleet.networkPlan.${v.container}.owns) tenants;
    }
    // lib.optionalAttrs v.bridged {
      controlEndpoint = {
        version = 2;
        transport = "bridge";
        host = v.container;
        port = 8000;
      };
    }
  ) config.fleet.vpnEgress;

  # Apps with a tracked site/vault/apps/<name>-env.sops. A FACT, read from the
  # same directory listing declarations.nix reads, not a setting: this is the
  # only thing that decides whether an app gets operator secrets, so the page
  # shows it and offers no switch. The registry (apps.json) carries settings;
  # the `apps` export domain (below) carries what Nix knows — and this belongs
  # on that side.
  #
  # The site directory is handed in rather than derived from the library's
  # location — same argument as the other consumer, spelled out in the library.
  operatorSecretFiles = import ../../platform/lib/operator-secrets-lib.nix {
    inherit lib;
    site = config.fleet.site.source;
  };
  operatorSecretApps = lib.attrNames operatorSecretFiles;
  # The sha256 of each file as this generation was built from it. A secret
  # written from the page is a commit, not running state; the Apply preview
  # hashes the committed file and lists the app as changed until a rebuild
  # catches up (agent service web/deploy/apply_inputs.rs `secret_changes`).
  operatorSecretHashes = lib.mapAttrs (_: builtins.hashFile "sha256") operatorSecretFiles;

  # The address, as Settings › General edits it (platform/site.nix). A
  # site.json that does not carry one yet gets `daedalus-app`: a host may
  # reserve the plain `daedalus` (fleet.reservedLabels) for a page it
  # publishes elsewhere, such as the project's landing page.
  cp = config.fleet.controlPlane;
  label = if cp.label != null then cp.label else "daedalus-app";

in

{
  options.fleet.modules.daedalus.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = "The box's own control plane, and the builder that turns a push into an image.";
  };

  options.fleet.daedalus.engineRevision = lib.mkOption {
    type = lib.types.nullOr lib.types.str;
    default = null;
    description = ''
      The engine commit this configuration locks, set by `lib.mkHost` from
      the engine flake; null for an engine read from a path (an override),
      which names no commit. The engine's own components that carry no
      release of their own (the service adapter, `daedalus-edge`) are
      compared as this commit on the engine's `main`.
    '';
  };

  options.fleet.daedalus.follow = lib.mkOption {
    type = lib.types.enum [
      "releases"
      "main"
    ];
    default = "releases";
    description = ''
      Which Daedalus the update moves this server to. `releases`: the newest
      published release, never an older one; the `daedalus` input is
      `github:<owner>/<repo>`. `main`: the newest commit of the branch the
      input names, for a server that builds Daedalus from its own clone.
    '';
  };

  options.fleet.daedalus.modulePages = lib.mkOption {
    type = lib.types.attrsOf lib.types.path;
    default = { };
    internal = true;
    description = ''
      The host's own modules' pages by module id: each module's `page/`
      folder in the config repo (D19). Set by `lib.mkHost` from the modules
      it discovers; the engine's own pages are found beside its modules. The
      browser files are built with both (ui/scripts/module-pages.mjs).
    '';
  };

  options.fleet.daedalus.routerProduct = lib.mkOption {
    type = lib.types.str;
    default = "";
    example = "Example AX3000";
    description = ''
      The product name printed on the LAN router, for the Network page. The one
      router fact the page cannot read off the device itself: its login page's
      build stamp carries model, hardware revision, firmware and build date,
      but not the retail name. Empty shows none.
    '';
  };

  options.fleet.daedalus.routerAdminUrl = lib.mkOption {
    type = lib.types.str;
    default = "https://${config.fleet.gateway}/";
    defaultText = lib.literalExpression ''"https://${config.fleet.gateway}/"'';
    example = lib.literalExpression ''"https://${config.fleet.gateway}/login"'';
    description = ''
      Where the Network page sends the operator to administer the LAN router:
      its admin login, over HTTPS (a person about to type a password). Every
      vendor puts the login somewhere else on the device.
    '';
  };

  options.fleet.reservedLabels = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule {
        options = {
          reason = lib.mkOption {
            type = lib.types.str;
            example = "is the project's landing page, a record this box does not own.";
            description = "Why, as the rest of a sentence that starts with the label: what the app shows the operator who tried it.";
          };
          owners = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            example = [ "fleet.cloudflareRoutes.daedalus-hooks" ];
            description = "The entries that publish the label on purpose (`fleet.<registry>.<name>`), which the check leaves alone.";
          };
        };
      }
    );
    default = { };
    description = ''
      Labels under `fleet.baseDomain` that no app, webApp, route or control
      plane address may take. The engine reserves `hooks`, the GitHub App's
      webhook; a host adds the names it publishes outside this box (a record
      at its DNS provider that no fleet hostname names, which a collision
      check would never see and the tunnel's route sync would reconcile
      away). The build asserts them, and the app refuses them at the edit.
    '';
  };

  options.fleet.daedalus.boardsDir = lib.mkOption {
    type = lib.types.str;
    readOnly = true;
    default = boardsDir;
    description = ''
      Where the System › Motherboard tab asks for the vendor pages it cannot
      read itself and finds them answered: it writes `request.json` (the pages
      it wants), and a host's own job, run as the operator, answers each as
      `<id>.json` (ui/src/lib/dashboard/board-releases.ts has the shapes).
      Nothing root reads lives here.
    '';
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable {
    # Two directories the operator's readers share with the controller
    # (daedalus-lib.nix).
    fleet.statePaths.${workspaceIconsDir}.owner = "operator";
    fleet.statePaths.${boardsDir}.owner = "operator";

    # The control plane's address: the ingress adapter, which relays to the
    # controller's web socket (controller.nix pins the route to the adapter's
    # own bridge). It is no entry of the apps registry, so an Apply cannot take
    # down the interface that would undo it. The reader's token counts only
    # without traefik's proof on the request (agent/src/service/web/mod.rs),
    # so the proof stays.
    fleet.webApps.daedalus = {
      hostname = at label;
      # After a rename the old address keeps answering until the new one is
      # confirmed from (Settings › General), so a label that does not work
      # cannot lock the operator out.
      aliases = lib.optional (cp.previousLabel != null && cp.previousLabel != label) (
        at cp.previousLabel
      );
      serviceName = "daedalus-edge";
      port = 8080;
      proxyProof = true;
      healthPath = "/api/healthz";
    };

    # The census asks the control plane whether it answers, and whether a
    # build or an Apply has run for longer than any finishes in
    # (platform/census).
    fleet.census.checks.control-plane = {
      description = "The control plane answers its health route and its MCP door; no build or Apply is stuck";
      command =
        config.fleet.census.mkCheck "control-plane"
          [
            pkgs.curl
            pkgs.jq
            pkgs.gawk
            pkgs.coreutils
            config.systemd.package
          ]
          {
            HOST = config.fleet.webApps.daedalus.hostname;
            LAN_IP = config.fleet.lanIp;
            BUILD_MAX_MIN = "120";
            APPLY_MAX_MIN = "60";
          }
          ./assets/census-control-plane.sh;
    };

    # A reserved label is not an app's to take, whatever door the claim comes
    # through — a webApp, an app's hostname or alias, the control plane's
    # address, a route — bar the entries that publish it on purpose (its
    # `owners`). The app refuses the same labels at the edit (it reads them
    # from the publishing export); this is the build refusing them.
    assertions =
      let
        claims =
          lib.mapAttrsToList (n: w: {
            what = "fleet.webApps.${n}";
            hosts = [ w.hostname ] ++ w.aliases;
          }) config.fleet.webApps
          ++ lib.mapAttrsToList (n: a: {
            what = "fleet.apps.${n}";
            hosts = lib.optional (a.hostname != null) a.hostname ++ a.hostnameAliases;
          }) config.fleet.apps
          ++ lib.mapAttrsToList (n: r: {
            what = "fleet.traefikRoutes.${n}";
            hosts = [ r.host ] ++ r.extraHosts;
          }) config.fleet.traefikRoutes
          ++ lib.mapAttrsToList (n: r: {
            what = "fleet.cloudflareRoutes.${n}";
            hosts = [ r.hostname ];
          }) config.fleet.cloudflareRoutes;

        # One assertion per reserved label, naming whoever claimed it.
        reservedAssertions = lib.mapAttrsToList (
          label: r:
          let
            host = at label;
            offenders = map (c: c.what) (
              lib.filter (c: lib.elem host c.hosts && !(lib.elem c.what r.owners)) claims
            );
          in
          {
            assertion = offenders == [ ];
            message = "${host} is reserved: ${label} ${r.reason} ${lib.concatStringsSep ", " offenders} cannot use it.";
          }
        ) config.fleet.reservedLabels;
      in
      reservedAssertions
      ++ [
        # The spine the control plane runs on: the apps it builds and deploys,
        # the registry it pushes them to, traefik in front of it, and the
        # cluster the apps' databases are on. Every module here defines into
        # those without a guard of its own.
        (
          let
            missing = lib.filter (m: !config.fleet.modules.${m}.enable) [
              "apps"
              "traefik"
              "pocket-id"
              "registry"
              "app-db"
            ];
          in
          {
            assertion = missing == [ ];
            message = "fleet.modules.daedalus needs ${lib.concatStringsSep ", " missing} switched on (fleet.modules.<id>.enable).";
          }
        )
        {
          assertion = haveGithubApp -> config.fleet.github.app != null;
          message = "site/vault/github-app.sops is in the flake, but site.json has no github.app. The token minter signs as the App's clientId and finds its installation by ownerId, so the two land together: retry the Apply from Settings › Accounts › GitHub, which writes both in one commit.";
        }
      ];

    # Publish the same tenant list from the typed network groups.
    fleet.export.domains.publishing.data.vpnEgress = vpnEgress;
    # Where the listeners behind the exit answer, from the module reader's own
    # links to them.
    fleet.export.domains.publishing.data.services =
      lib.mapAttrs
        (_: peer: {
          inherit (peer.address) host port;
        })
        (
          lib.filterAttrs (_: peer: peer.address != null && peer.address.protocol == "tcp") (
            config.fleet.networkPlan.daedalus-modules.peers or { }
          )
        );
    # A tenant-only move and a change to the owner itself have different
    # restart scopes. Keep fixed tenants visible without offering a move.
    fleet.export.domains.publishing.data.exitPlacement = {
      version = 1;
      runs = config.fleet.exitPlacement;
      restartByOwner = builtins.listToAttrs (
        map (v: lib.nameValuePair v.container ([ v.container ] ++ v.tenants)) vpnEgress
      );
    };
    # And the labels no app may take, for the app to refuse at the edit what
    # the assertions above refuse at the build.
    fleet.export.domains.publishing.data.reservedLabels = lib.mapAttrs (
      _: r: r.reason
    ) config.fleet.reservedLabels;

    # What only Nix knows about the app registry (agent service
    # web/deploy/reads.rs). Every app is the registry's: none is declared by
    # hand in nix.
    fleet.export.domains.apps.data = {
      nixManaged = { };
      inherit operatorSecretApps operatorSecretHashes;
      inherit (config.fleet.registry) publicClientSettings;
    };
  };
}
