# Validate declared edges before evaluating generated service definitions.
{
  lib,
  config,
  options,
  ...
}:
let
  definitions = config.fleet.moduleDefinitions;
  inherit (import ./parts.nix { inherit lib; }) containerOf;
  selected = lib.mapAttrsToList (id: _: {
    inherit id;
    enabled = config.fleet.modules.${id}.enable or false;
    module = id;
    node = config.networking.hostName;
  }) definitions;
  providers = lib.concatMap (
    i:
    lib.optionals i.enabled (
      map (role: {
        name = role;
        value = i.id;
      }) (lib.attrNames definitions.${i.id}.provides)
    )
  ) selected;
  roles = builtins.listToAttrs providers;
  # A role that a module with its own code cannot be without and nobody does:
  # its code asks for the provider, and is told so in words. An app that is
  # only data hears it from the plan.
  nobody = lib.listToAttrs (
    lib.concatMap (
      i:
      let
        m = definitions.${i.id};
      in
      lib.concatMap (
        n:
        lib.optional (i.enabled && n ? role && n.missing == "block" && !(roles ? ${n.role})) {
          name = n.role;
          value = throw (
            if n.role == "database" then
              "${m.name} and its database must be on the same computer, and ${i.node} has no database. Turn the database on there, or put ${m.name} where its database is"
            else
              "${m.name} cannot run without ${n.role}, and nothing on ${i.node} does that. ${n.reason}"
          );
        }
      ) (lib.attrValues m.needs)
    ) (lib.filter (i: definitions.${i.id} ? native || definitions.${i.id}.kind != "app") selected)
  );
  # What the platform does itself, with no module to choose.
  platformRoles = [ "mail" ];
  given = lib.optional config.fleet.mail.enable "mail";
  # The module a definition comes from, by the file that wrote it
  # (inventory.nix's rule): what lets an action name only its own verb.
  owner =
    file:
    let
      match = builtins.match ".*/(modules|stacks)/([^/]+)/.*" file;
    in
    if match == null then null else builtins.elemAt match 1;
  verbOpt = options.fleet.daedalus.rootVerbs or null;
  verbOwners =
    if verbOpt == null then
      { }
    else
      lib.zipAttrsWith (_: lib.unique) (
        map (d: lib.mapAttrs (_: _: owner d.file) d.value) verbOpt.definitionsWithLocations
      );
  verbs = lib.mapAttrs (name: v: {
    inherit (v)
      unit
      timeoutSec
      selectors
      patterns
      ;
    owners = verbOwners.${name} or [ ];
  }) (config.fleet.daedalus.rootVerbs or { });
  # Project ownership (inventory.nix), with a unit kept only by the one module
  # or stack that writes it: a unit another one also defines (wg-easy adding
  # to the controller's) belongs to neither page, nor to either's impact.
  unitWriters = lib.zipAttrsWith (_: lib.unique) (
    lib.concatMap (d: lib.optional (owner d.file != null) (lib.mapAttrs (_: _: owner d.file) d.value)) (
      options.systemd.services.definitionsWithLocations or [ ]
    )
  );
  inventory = lib.mapAttrs (
    _: inv:
    inv
    // {
      unitContributions = lib.filter (u: lib.length (unitWriters.${u} or [ ]) <= 1) inv.unitContributions;
    }
  ) (import ./inventory.nix { inherit lib; } { inherit config options; }).modules;
  faces = import ./faces.nix { inherit lib; } {
    inherit definitions verbs;
    enabled = id: config.fleet.modules.${id}.enable or false;
    inherit inventory;
    webApps = lib.mapAttrs (_: w: {
      inherit (w) hostname;
      healthPath = w.healthPath or null;
    }) config.fleet.webApps;
    settingOf = id: name: config.fleet.modules.${id}.${name} or null;
  };
  # What uses an account: the modules, stacks and platform parts whose files
  # define one of its vault entries, where that definition is live.
  live =
    v:
    let
      t = v._type or null;
    in
    if t == "if" then
      v.condition && live v.content
    else if t == "merge" then
      lib.any live v.contents
    else if t == "override" || t == "order" then
      live v.content
    else
      true;
  user =
    file:
    let
      match = builtins.match ".*/(modules|stacks|platform)/([^/]+)/.*" file;
    in
    if match == null then null else builtins.elemAt match 1;
  usersOf =
    option: names:
    lib.concatMap (
      d:
      lib.optionals (user d.file != null) (
        lib.concatMap (n: lib.optional (d.value ? ${n} && live d.value.${n}) (user d.file)) names
      )
    ) (option.definitionsWithLocations or [ ]);
  # Every module's release bindings (`updates.releases`), merged: an id names
  # one binding on the whole box.
  releaseIds = lib.concatMap (def: lib.attrNames (def.updates.releases or { })) (
    lib.attrValues definitions
  );
  releases = lib.foldl' (acc: def: acc // (def.updates.releases or { })) { } (
    lib.attrValues definitions
  );
  infrastructure = import ./infrastructure.nix { inherit lib; } {
    inherit definitions;
    enabled = id: config.fleet.modules.${id}.enable or false;
    inherit inventory;
    given = platformRoles;
    accounts = lib.mapAttrs (_: a: {
      inherit (a) label settings;
      users =
        usersOf (options.sops.secrets or { }) a.secrets
        ++ usersOf (options.sops.templates or { }) a.templates;
    }) config.fleet.accounts;
  };
  # The catalog: what can be installed, its needs and setup (catalog-view.nix).
  catalog = import ./catalog-view.nix { inherit lib; } {
    inherit definitions inventory given;
    enabled = id: config.fleet.modules.${id}.enable or false;
    webApps = lib.mapAttrs (_: w: { inherit (w) hostname; }) config.fleet.webApps;
    vaultHas = id: slot: builtins.pathExists (config.fleet.site.moduleVault + "/${id}/${slot}");
  };
  ownership = import ./ownership.nix { inherit lib; } { inherit config options definitions; };
  resolved = import ./resolve.nix { inherit lib; } {
    inherit selected roles given;
    definitions = lib.attrValues definitions;
    revision = config.system.configurationRevision;
  };
in
{
  imports = [ ./accounts.nix ];
  options.fleet.moduleDefinitions = lib.mkOption {
    type = lib.types.attrsOf lib.types.raw;
    internal = true;
    default = { };
  };
  options.fleet.offers = lib.mkOption {
    type = lib.types.attrsOf lib.types.raw;
    internal = true;
    readOnly = true;
    description = "Who does what here: a role to its `module`, and the `run`, `port` and `path` that module says answers. What code uses instead of another app's container name.";
    default =
      removeAttrs nobody given
      // lib.mapAttrs (
        role: module:
        let
          m = definitions.${module};
          offer = m.provides.${role};
        in
        offer
        // {
          inherit module;
        }
        // lib.optionalAttrs (offer ? run) { run = containerOf module offer.run m; }
      ) roles;
  };
  config._module.args.appRun = import ./app-run.nix {
    inherit lib;
    inherit (config) fleet;
  };
  # Roles, providers, dependents and accounts (infrastructure.nix).
  config.fleet.export.domains.infrastructure = {
    schemaVersion = 1;
    inherit (infrastructure) data;
  };
  # Apps, connectors and packages, on or off (wave 6.6.6).
  config.fleet.export.domains.catalog = {
    schemaVersion = 1;
    inherit (catalog) data;
  };
  # Whose is each unit and container (ownership.nix).
  config.fleet.export.domains.ownership = {
    schemaVersion = 1;
    data = removeAttrs ownership [
      "state"
      "databases"
      "needs"
      "writes"
    ];
  };
  # Where each service's state is kept (copies.nix).
  config.fleet.export.domains.copies = {
    schemaVersion = 1;
    data = import ./copies.nix { inherit lib; } {
      inherit config ownership;
      provider = role: infrastructure.data.roles.${role}.provider or null;
    };
  };
  # How System › Updates groups and draws each module's pins: the module's
  # name and mark unless its `updates` says otherwise, and the module whose
  # updates are decided with its own (`with`). Every module defines its own
  # entry, so the engine's grouping table names none of them.
  config.fleet.export.domains.updates.data.groups = lib.mapAttrs (
    _: def:
    let
      u = def.updates or { };
    in
    {
      label = u.label or def.name;
      icon = u.icon or def.icon;
    }
    // lib.optionalAttrs (u ? "with") { "with" = u."with"; }
  ) definitions;
  # Where each binding's release notes live, declared beside the module that
  # runs it (`updates.releases`): System › Updates, a page's gap and the feed
  # reader read the engine's own tables and these, so the engine names no
  # stack outside its catalog. `container` marks a binding that is the
  # notes of the pinned container of that name.
  config.fleet.export.domains.updates.data.releases = releases;
  # The rail's pages, by the module that fronts each (faces.nix).
  config.fleet.export.domains.faces = {
    schemaVersion = 1;
    inherit (faces) data;
  };
  config.assertions = lib.mkBefore [
    {
      assertion = faces.errors == [ ];
      message = "module.json faces: ${lib.concatStringsSep "; " faces.errors}";
    }
    {
      assertion = lib.length releaseIds == lib.length (lib.unique releaseIds);
      message = "module.json updates.releases: an id is declared by two modules";
    }
    {
      assertion = lib.length providers == lib.length (lib.attrNames roles);
      message = "Multiple active providers for a singleton role";
    }
    {
      assertion = builtins.deepSeq resolved true;
      message = "Module selection failed";
    }
  ];
}
