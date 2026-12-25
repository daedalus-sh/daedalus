{
  config,
  lib,
  options,
  ...
}:

# fleet.site — the site directory: the one place in the operator's
# configuration that daedalus writes, and the seam through which nix reads it.
#
# The box is two repositories: an ENGINE (public, a single NixOS module
# import) and the operator's own CONFIG flake — hardware, host identity,
# whatever they hand-write — with one directory, `site/`, that holds what
# this particular box IS as plain JSON: its domain, its addresses, its app
# registry, its encrypted secrets. Only that directory changes when an
# operator configures the box from the UI, and it is the one directory a web
# UI can safely write to, because nothing in it is code.
#
#   path     the host agents' door — the directory daedalus writes (Apply
#            and secret-set). A runtime string.
#   source   the MODULE side — the same directory as nix sees it: `./site` in
#            the operator's flake, a store path at eval. Null fails eval.
#            Nix must never read `path` directly: it is a runtime string, and
#            eval is pure.
#
# site.json is THE SOURCE of the site constants: the domain, the LAN address
# and interface, the gateway, the WAN host, the DHCP scope, the DNS
# upstreams, the mail identities, the timezone and the Cloudflare zone,
# account and tunnel ids. They are defined HERE from the document and nowhere
# else, so editing one in the UI is a commit to site/ and a rebuild, and
# nothing can drift. The parts of site.json that are NOT sourced (hostname,
# owner, operator) are asserted equal to the configuration instead.
#
# The Cloudflare identity is the BOX's, not the tunnel's, which is why it
# lives here with the box's one API token (site/vault/) rather than in
# modules/cloudflared: traefik's DNS-01, ddclient and daedalus's DNS panel all
# read the token whether or not the tunnel runs, which is what lets the
# tunnel be switched off.
#
# The zone travels with the domain: daedalus offers the zones the DNS token
# can see and writes the pair together, because a domain whose zone id still
# names the old zone would point traefik's ACME challenge and the tunnel's
# DNS reconciler at the wrong place.
#
# `registry.file` is the same idea for the app registry: `site/apps.json`,
# and nothing else.
#
# Source control of that directory is the operator's business, with one
# exception the agents cannot delegate: a flake sees only git-TRACKED files,
# so what they write is always staged when the directory is in a work tree.
# Committing is a switch. See stacks/daedalus/host/site-lib.sh.

let
  cfg = config.fleet;

  # site.json as the module sees it.
  siteDoc = builtins.fromJSON (builtins.readFile "${cfg.site.source}/site.json");

  # site/nodes.json — the approved nodes and, since schema 2, the model
  # bindings, as the controller writes them (platform/nodes.nix says what is
  # in it and why so little; lib/nodes-lib.nix reads it). Optional: a box
  # with no nodes has no file. A document from a newer control plane fails
  # here by name rather than as a missing attribute.
  nodesFile = "${cfg.site.source}/nodes.json";
  nodesDoc =
    if builtins.pathExists nodesFile then builtins.fromJSON (builtins.readFile nodesFile) else null;
  nodesRead = import ./lib/nodes-lib.nix { inherit lib; } nodesDoc;

  haveCloudflareToken = builtins.pathExists "${cfg.site.source}/vault/cloudflare-api-token.sops";

  imageLock = "${cfg.site.source}/images.lock.json";

  storageFile = "${cfg.site.source}/storage.json";
  storage = import ./lib/storage-lib.nix { inherit lib; } (builtins.readFile storageFile);

  modulesFile = "${cfg.site.source}/modules.json";
  policy =
    if builtins.pathExists modulesFile then
      import ./lib/modules-lib.nix { inherit lib; } {
        source = builtins.readFile modulesFile;
        declarations = options.fleet.modules;
      }
    else
      {
        modules = { };
        platform = { };
        warnings = [ ];
      };

  # site.json `modules.enabled` — the switches the control plane flips.
  #
  # An object, id → bool, holding ONLY the modules the operator moved from
  # their page ("Switch off" on a service's page, the catalog, or Settings ›
  # Infrastructure): a module the document does not name keeps whatever the
  # host's own files say, so an old document changes nothing. A named id becomes a definition
  # of `fleet.modules.<id>.enable` at priority 60 — stronger than the plain
  # definition in `modules.json`, host Nix or a stack default,
  # weaker than a `mkForce` a host writes on purpose. Two things are refused
  # at eval rather than crashing it: an id no imported module declares (a
  # document from a box that runs a stack this one lacks), and a structural
  # module switched off (below).
  siteSwitches = (siteDoc.modules or { }).enabled or { };
  declaredSwitches = builtins.attrNames options.fleet.modules;
  knownSwitches = lib.filterAttrs (id: _: builtins.elem id declaredSwitches) siteSwitches;
  unknownSwitches = builtins.attrNames (removeAttrs siteSwitches declaredSwitches);
  structuralOff = builtins.attrNames (
    lib.filterAttrs (id: on: !on && builtins.elem id cfg.structuralModules) knownSwitches
  );

  # site.json `modules.web` — where a module's published hostnames answer
  # and whether the tunnel carries them: the two facts a service's page
  # lets the operator move beside its switch (the cog on the page, in the
  # catalog, or on Settings › Infrastructure). Keyed by the webApp's name, `fleet.webApps.<name>`,
  # holding only what the operator set. `label` is the one label under the
  # base domain — the hostname becomes `<label>.<baseDomain>`, never a full
  # hostname in the document, because one label is all the wildcard
  # certificate matches and the control plane already validates it as such.
  # `public` is `exposeRemotely`. Each present, non-null field becomes a
  # definition at priority 60, like a switch: stronger than a module's own
  # hostname (`hc.` for healthchecks, `status.` for gatus) or its policy's
  # default, weaker than a host's mkForce. A name this host publishes
  # nothing under is refused by the assertion below, by name; the stray
  # entry would also trip publishing.nix's one-upstream assertion.
  siteWeb = (siteDoc.modules or { }).web or { };

  # The same three choices in their own place since wave 6.5.5: a module's
  # settings in modules.json (modules-lib.nix `platform`). `players` and
  # `hiddenProjects` are the module's roster and hidden list, `label` the
  # label of the hostname it publishes under its own id. site.json, while it
  # names one, still wins: the control plane writes an edit there until its
  # writer moves, and a value the operator never moved stays in modules.json.
  inherit (policy) platform;
  baseOf = key: lib.mapAttrs (_: s: s.${key}) (lib.filterAttrs (_: s: s ? ${key}) platform);
  webAll =
    siteWeb
    // lib.mapAttrs (
      id: label:
      let
        w = siteWeb.${id} or { };
      in
      w // lib.optionalAttrs (w.label or null == null) { inherit label; }
    ) (baseOf "label");
  webOverride =
    w:
    lib.optionalAttrs (w.label or null != null) {
      hostname = lib.mkOverride 60 "${w.label}.${cfg.baseDomain}";
    }
    // lib.optionalAttrs (w.public or null != null) { exposeRemotely = lib.mkOverride 60 w.public; };
  # site.json `modules.players` — who may join a game server, moved from its
  # page. Keyed by module id, each a list of accounts: the name as the
  # vendor spells it, the vendor's id for it, and whether it runs commands.
  # The control plane resolves both from the vendor before it writes one, so
  # a stack can admit by id and never looks a name up at start. Unlike
  # `enabled` and `web` this is not an override of anything: a stack that
  # reads it takes it as its whole roster. An id no imported module declares
  # is refused below, like a switch.
  legacyPlayers = (siteDoc.modules or { }).players or { };
  unknownPlayers = builtins.attrNames (removeAttrs legacyPlayers declaredSwitches);
  sitePlayers = baseOf "players" // legacyPlayers;

  # site.json `modules.hiddenProjects` — the projects a coding-agent server
  # keeps out of its list, switched from its page. Keyed by module id, each a
  # list of workspace roots; every other project stays shown. An id no
  # imported module declares is refused below, like a roster.
  legacyHidden = (siteDoc.modules or { }).hiddenProjects or { };
  unknownHidden = builtins.attrNames (removeAttrs legacyHidden declaredSwitches);
  siteHidden = baseOf "hiddenProjects" // legacyHidden;

  unknownWeb = builtins.attrNames (
    lib.filterAttrs (
      n: _:
      let
        w = cfg.webApps.${n};
      in
      w.serviceName == null && w.serviceUrl == null && w.traefikService == null
    ) webAll
  );

  same = name: a: b: {
    assertion = a == b;
    message = "site.json disagrees with the configuration about ${name}: site.json says ${builtins.toJSON a}, configuration.nix says ${builtins.toJSON b}. This value is not yet sourced from site.json; write site.json again from Settings › Site.";
  };
in
{
  options.fleet = {
    httpSelections = lib.mkOption {
      readOnly = true;
      type = lib.types.raw;
      description = "Validated HTTP overrides with legacy reach precedence.";
      default = import ./lib/http-policy.nix { inherit lib; } {
        legacy = siteWeb;
        overrides = cfg.allocations.overrides.http or { };
        entries = lib.mapAttrs (
          _: w:
          {
            enabled = w.sitePolicy != null;
            gated = w.auth == "oidc";
          }
          // (if w.sitePolicy == null then { } else w.sitePolicy)
        ) cfg.webApps;
      };
    };
    # The modules a running box cannot do without: the control plane refuses
    # to switch these off from its pages, and site.json naming one off is an
    # eval error. The engine's default is its own spine — the proxy every
    # hostname rides, the identity provider that gates the control plane,
    # the cluster, the resolver the box itself resolves through, the
    # registry the apps pull from, the log and metric pipeline, the apps
    # platform daedalus IS an app on, and daedalus itself. A host appends
    # what its own stacks make structural (a netns owner with tenants, a
    # gateway whose sidecars write into another stack's bridge) in
    # custom/; the module-system rule in the reference host's
    # repository is the reasoning per stack. The spine is a DEFINITION below,
    # not the option's default: list definitions concatenate, a default is
    # replaced by the first one.
    structuralModules = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Module ids the control plane must not switch off; site.json switching one off fails evaluation. The engine defines its spine; a host appends its own.";
    };

    # Why each structural module stays on, in a sentence the control plane
    # shows beside its switch and in the refusal. The engine says it for its
    # spine; a host says it for what it appends. A structural id with no
    # sentence is shown as structural without a story.
    structuralWhy = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      default = { };
      description = "Module id → why it stays on, shown beside a structural switch and in the refusal to move it.";
    };

    site = {
      labels = lib.mkOption {
        internal = true;
        readOnly = true;
        type = lib.types.attrsOf lib.types.str;
        default = lib.mapAttrs (_: w: w.label) (lib.filterAttrs (_: w: w.label or null != null) webAll);
        description = "webApp name → the label the site chose for its hostname. A module that needs its hostname before `fleet.webApps` is known reads it here.";
      };

      public = lib.mkOption {
        internal = true;
        readOnly = true;
        type = lib.types.attrsOf lib.types.bool;
        default = lib.mapAttrs (_: w: w.public) (lib.filterAttrs (_: w: w.public or null != null) webAll);
        description = "webApp name → whether the site opens it to the internet, where site.json says. What a plan reads: `fleet.webApps` comes after it.";
      };

      path = lib.mkOption {
        type = lib.types.str;
        default = "${cfg.config.repo}/site";
        defaultText = lib.literalExpression ''"''${config.fleet.config.repo}/site"'';
        description = ''
          The site directory on disk: `site/` inside the operator's
          configuration repository, where the host agents write. Stating it
          is only needed when the configuration lives somewhere else.

          A path for HOST AGENTS only. The module side reads `fleet.site.source`,
          which is the same directory as nix sees it — a store path.
        '';
      };

      # Vault consumers embed the directory store path. The applied registry
      # snapshot is generated from the evaluated runtime fields.
      # Keep evaluation-only policy out of that path so moving a switch to
      # JSON cannot invalidate every secret manifest or snapshot unit. site.json
      # is evaluation-only too (platform/site.nix reads it from `source`): its
      # edits rebuild only what they change (wave 6.5.5's identical-system proof).
      runtimeSource = lib.mkOption {
        internal = true;
        readOnly = true;
        type = lib.types.path;
        default =
          if
            builtins.isPath cfg.site.source
            && (
              builtins.pathExists modulesFile
              || builtins.pathExists storageFile
              || builtins.pathExists imageLock
              || builtins.pathExists cfg.site.moduleVault
            )
          then
            builtins.path {
              path = cfg.site.source;
              filter =
                path: _:
                !(builtins.elem path (
                  map (name: toString (cfg.site.source + "/${name}")) [
                    "apps.json"
                    "site.json"
                    "modules.json"
                    "network.json"
                    "storage.json"
                    "tools.json"
                    "images.lock.json"
                    "vault/modules"
                  ]
                ));
            }
          else
            cfg.site.source;
      };

      imagePinAliases = lib.mkOption {
        type = lib.types.attrsOf lib.types.str;
        default = { };
        description = "Update row ID to the single lock entry that owns a shared build base or image.";
      };

      lockedImages = lib.mkOption {
        internal = true;
        readOnly = true;
        type = lib.types.attrsOf lib.types.str;
        default =
          if builtins.pathExists imageLock then
            import ./lib/image-lock.nix { inherit lib; } (builtins.readFile imageLock)
          else
            { };
      };

      moduleVault = lib.mkOption {
        internal = true;
        readOnly = true;
        type = lib.types.path;
        default = cfg.site.source + "/vault/modules";
        description = "Module ciphertext grouped by module id. Each consumer selects its own file.";
      };

      source = lib.mkOption {
        type = lib.types.path;
        description = ''
          Where nix READS site data from: `./site` in the operator's flake
          (a store path), never `fleet.site.path`. No default: there is no
          fallback location.
        '';
      };

      players = lib.mkOption {
        type = lib.types.attrsOf (
          lib.types.listOf (
            lib.types.submodule {
              options = {
                # Held to the charsets the vendors allow: these reach rendered
                # files and RCON command lines.
                name = lib.mkOption {
                  type = lib.types.strMatching "[A-Za-z0-9_]{1,16}";
                  description = "The account's name as the vendor spells it.";
                };
                uuid = lib.mkOption {
                  type = lib.types.strMatching "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
                  description = "The vendor's id for the account, dashed and lower-case. What a server admits on; a rename does not change it.";
                };
                op = lib.mkOption {
                  type = lib.types.bool;
                  default = false;
                  description = "Whether the account may run server commands.";
                };
              };
            }
          )
        );
        default = { };
        description = ''
          Who may join each game server, by module id: the module's
          `settings.players` in modules.json, or site.json
          `modules.players.<id>` while it names the id (the control plane
          writes an edit from the server's page there). Defined from the site
          files only; a host does not set it. A module absent here has no roster from the document; what it
          does then is its own choice.
        '';
      };

      hiddenProjects = lib.mkOption {
        # One absolute path per entry, on one line: a stack hands the list to
        # a script line by line.
        type = lib.types.attrsOf (lib.types.listOf (lib.types.strMatching "/[^\n\r]*"));
        default = { };
        description = ''
          The workspace roots a coding-agent server keeps out of its project
          list, by module id: the module's `settings.hiddenProjects` in
          modules.json, or site.json `modules.hiddenProjects.<id>` while it
          names the id. Every other project stays shown. Defined from the site
          files only; a host does not set it.
        '';
      };
    };

    registry.file = lib.mkOption {
      type = lib.types.path;
      description = ''
        The app registry daedalus exports and `modules/apps/declarations.nix`
        builds from — NOT the container registry (`fleet.webApps.registry`,
        the zot). Defined from `fleet.site.source`: `<source>/apps.json`.
      '';
    };

    # The network facts. Declared here because site.json is their source
    # (defined below); lanIp, baseDomain and wanHost are declared with the
    # publishing layer that reads them.
    lanInterface = lib.mkOption {
      type = lib.types.str;
      description = "The NIC carrying fleet.lanIp. Hardware, and the one place the name is written.";
    };
    gateway = lib.mkOption {
      type = lib.types.str;
      description = "The LAN's default gateway — the router.";
    };
    dnsUpstreams = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      description = "Where pi-hole forwards what it does not answer itself.";
    };
    dhcp = {
      active = lib.mkOption {
        type = lib.types.bool;
        description = "Whether pi-hole serves DHCP for the LAN.";
      };
      router = lib.mkOption {
        type = lib.types.str;
        description = "The router pi-hole hands out to DHCP clients.";
      };
      start = lib.mkOption {
        type = lib.types.str;
        description = "First address of the DHCP pool.";
      };
      end = lib.mkOption {
        type = lib.types.str;
        description = "Last address of the DHCP pool.";
      };
      leaseTime = lib.mkOption {
        type = lib.types.str;
        description = "DHCP lease time, in dnsmasq's notation (`8h`).";
      };
    };

    # The control plane's own address, as a label under the domain. Sourced
    # here and consumed by stacks/daedalus: the label is the only part a person
    # edits — the scheme is always https and the domain is `baseDomain`.
    controlPlane = {
      label = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = ''
          `<label>.<baseDomain>` is where the control plane answers
          (site.json `identity.controlPlane`). Null is `daedalus-app`.
        '';
      };
      previousLabel = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = ''
          The label before the last rename, still served as an alias until
          the operator confirms the new address from the new address itself
          (site.json `identity.controlPlanePrevious`). Null once confirmed —
          a rename can never lock the operator out of the page that undoes it.
        '';
      };
    };
  };

  config = lib.mkMerge [
    {
      # Under a host's own pins: what it chose stands, and where it chose none it
      # runs what a server has proven.
      fleet.images = lib.mapAttrs (_: lib.mkDefault) (
        import ./lib/tested-images.nix { inherit lib; } (builtins.readFile ../tested/images.json)
      );
    }
    {
      fleet.images =
        cfg.site.lockedImages
        // lib.mapAttrs (_: owner: cfg.site.lockedImages.${owner}) cfg.site.imagePinAliases;
      assertions = lib.mapAttrsToList (id: owner: {
        assertion =
          !(builtins.hasAttr id cfg.site.lockedImages) && builtins.hasAttr owner cfg.site.lockedImages;
        message = "Image alias ${id} must point directly to a distinct lock entry (${owner})";
      }) cfg.site.imagePinAliases;
    }
    (lib.mkIf (builtins.pathExists storageFile) {
      fleet = {
        inherit (storage) data;
        zfs = { inherit (storage.zfs) datasets arcMaxBytes; };
        backup.replications = storage.backup.replications;
      };
    })
    {
      fleet.modules = policy.modules;
      inherit (policy) warnings;
      assertions = lib.mapAttrsToList (id: _: {
        assertion = !(builtins.elem id cfg.structuralModules) || cfg.modules.${id}.enable;
        message = "site/modules.json modules.${id}.enabled cannot disable a structural module";
      }) policy.modules;
    }
    {
      # The engine's spine, structural on every host.
      fleet.structuralModules = [
        "app-db"
        "apps"
        "cloudflared"
        "daedalus"
        "gatus"
        "healthchecks"
        "logging"
        "monitoring"
        "pihole"
        "pocket-id"
        "registry"
        "traefik"
      ];
      fleet.structuralWhy = {
        traefik = "every address is answered through it";
        pocket-id = "it signs people in, here too";
        app-db = "every app and most services keep their data in it";
        pihole = "the server and the whole house ask it for names";
        registry = "every app is stored in it and started from it";
        logging = "every log you read here comes from it";
        monitoring = "every figure you read here comes from it";
        apps = "it runs all of your apps";
        daedalus = "it is what you are reading";
        cloudflared = "what is open to everyone comes in through it";
        gatus = "it says what is up and what is down";
        healthchecks = "it notices when a timed job did not run";
      };
    }
    {
      # The sourced constants. Plain definitions, not mkDefault: there must be
      # exactly one place these are written, and it is the document.
      fleet = {
        # The switches the document names, at a priority the host's own files
        # yield to. Only declared ids reach a definition; the rest are the
        # assertion below, which is why this cannot be an "option does not
        # exist" crash.
        modules = lib.mapAttrs (_: on: {
          enable = lib.mkOverride 60 on;
        }) knownSwitches;

        # The hostnames and exposure the document moves (`modules.web`).
        webApps = lib.mapAttrs (_: webOverride) webAll;

        # The app registry, beside site.json.
        registry.file = cfg.site.source + "/apps.json";

        # Fields picked by name, for the reason `nodes` gives below.
        site.players = lib.mapAttrs (
          _:
          map (p: {
            inherit (p) name uuid;
            op = p.op or false;
          })
        ) sitePlayers;

        site.hiddenProjects = siteHidden;

        # The fields are picked by name (lib/nodes-lib.nix) so a key the
        # control plane adds later cannot fail the submodule's type check
        # before this module learns it.
        inherit (nodesRead) nodes;
        nodeBindings = nodesRead.bindings;
        inherit (siteDoc.identity) baseDomain;
        inherit (siteDoc.network) lanIp;
        inherit (siteDoc.network) wanHost;
        lanInterface = siteDoc.network.interface;
        # Null until the owner states them.
        gateway = if siteDoc.network.gateway == null then "" else siteDoc.network.gateway;
        inherit (siteDoc.network) dnsUpstreams;
        dhcp = {
          inherit (siteDoc.network.dhcp)
            active
            router
            start
            end
            leaseTime
            ;
        };
        mail = {
          inherit (siteDoc.mail) sender alertTo;
        };
        cloudflare = {
          inherit (siteDoc.cloudflare) zoneId accountId tunnelId;
          tokenEnvFile =
            if haveCloudflareToken then config.sops.templates."cloudflare-api-token.env".path else null;
        };
        # `or`: a site.json written before these fields existed still builds,
        # and keeps the address stacks/daedalus declares. "" reads as unset.
        controlPlane =
          let
            unset = v: if v == "" then null else v;
          in
          {
            label = unset (siteDoc.identity.controlPlane or null);
            previousLabel = unset (siteDoc.identity.controlPlanePrevious or null);
          };
        # `or`: absent (or `"github": null`) until an App exists. The fields are
        # picked by name so a key the engine adds later cannot fail the
        # submodule's type check before this module learns about it.
        # Picked by name, like `app`. Absent until someone is trusted.
        github.trustedAccounts = map (a: { inherit (a) login id; }) (siteDoc.github.trustedAccounts or [ ]);
        github.app =
          let
            app = siteDoc.github.app or null;
          in
          if app == null then
            null
          else
            {
              inherit (app)
                id
                slug
                clientId
                htmlUrl
                owner
                ownerId
                ;
            };
      };

      # The box's ONE Cloudflare API token. Its only home is site/vault/, where
      # Settings › Accounts writes a replacement: a binary sops file holding
      # the raw value. The one template renders it under lego's variable name
      # CF_DNS_API_TOKEN, the dotenv line every consumer reads (traefik's
      # DNS-01, ddclient, route-sync, daedalus), and each consumer adds its own
      # unit to `restartUnits`, so a rotation reaches them without the manual
      # restart the false-success trap otherwise demands.
      # Scopes it needs: Zone:Read + DNS:Edit (all zones) and Account "Cloudflare
      # One Connector: cloudflared" Read (daedalus's tunnel panels).
      # A site with no Cloudflare account has no such file and nothing to render.
      sops.secrets."cloudflare-api-token" = lib.mkIf haveCloudflareToken {
        sopsFile = "${cfg.site.runtimeSource}/vault/cloudflare-api-token.sops";
        format = "binary";
      };
      sops.templates."cloudflare-api-token.env" = lib.mkIf haveCloudflareToken {
        content = ''
          CF_DNS_API_TOKEN=${config.sops.placeholder."cloudflare-api-token"}
        '';
        owner = cfg.operator.user;
      };

      # Every container gets it as TZ (platform/podman.nix), so a change here
      # restarts the fleet on the next switch. That is what changing a timezone
      # means on this box, not a side effect of how it is sourced.
      # Over the one an installer wrote in configuration.nix.
      time.timeZone = lib.mkOverride 90 siteDoc.identity.timezone;

      # The document's refusals (ids and hostnames this host lacks, a
      # structural module switched off), then belt and braces for what is NOT sourced: those must agree exactly, and
      # a stale copy fails the build rather than a page three days later.
      assertions =
        lib.mapAttrsToList (
          id: row:
          let
            w = cfg.webApps.${id};
          in
          {
            assertion =
              (row.reach == null || w.exposeRemotely == (row.reach == "public"))
              && (row.signIn == null || (w.auth == "oidc") == (row.signIn == "box"));
            message = "HTTP selection for ${id} conflicts with a forced host setting.";
          }
        ) cfg.httpSelections
        ++ [
          {
            assertion = unknownSwitches == [ ];
            message = "site.json modules.enabled names modules this host does not import: ${lib.concatStringsSep ", " unknownSwitches}. Switch them from a host that runs them, or remove the entries.";
          }
          {
            assertion = structuralOff == [ ];
            message = "site.json modules.enabled switches off structural modules: ${lib.concatStringsSep ", " structuralOff}. These are in fleet.structuralModules; a running box cannot do without them.";
          }
          {
            assertion = unknownPlayers == [ ];
            message = "site.json modules.players names modules this host does not import: ${lib.concatStringsSep ", " unknownPlayers}. Move the roster from a host that runs them, or remove the entries.";
          }
          {
            assertion = unknownHidden == [ ];
            message = "site.json modules.hiddenProjects names modules this host does not import: ${lib.concatStringsSep ", " unknownHidden}. Switch them from a host that runs them, or remove the entries.";
          }
          {
            assertion = unknownWeb == [ ];
            message = "site.json modules.web or a modules.json label names hostnames this host does not publish: ${lib.concatStringsSep ", " unknownWeb}. Move them from a host that publishes them, or remove the entries.";
          }
          (same "hostname" siteDoc.identity.hostname config.networking.hostName)
          (same "owner" siteDoc.identity.owner cfg.github.owner)
          (same "operator.user" siteDoc.identity.operator.user cfg.operator.user)
          {
            assertion = cfg.github.app == null || cfg.github.app.ownerId == cfg.github.expectedOwnerId;
            message = "site.json github.app.ownerId (${toString cfg.github.app.ownerId}) is not fleet.github.expectedOwnerId (${toString cfg.github.expectedOwnerId}): the GitHub App must belong to the account this box trusts. If the account really changed, change fleet.github.expectedOwnerId in the host config deliberately.";
          }
        ]
        ++ map (message: {
          assertion = false;
          inherit message;
        }) nodesRead.errors;
    }
  ];
}
