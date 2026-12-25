# Whose is every unit and container of this machine: the module or own app
# that declares it, the control plane, or the operating system. "Everything
# that runs" joins this with what the init system says now.
#
# The owner is the file that writes a unit (inventory.nix's rule), never a
# guess from its name. A few generators write one unit for each entry of a
# registry (a database's bootstrap, a sign-in client's key): those belong to
# the module that wrote the entry, so `families` names the registry. A unit
# this configuration writes outside any module has no owner here, and is
# shown without one.
{ lib }:
{
  config,
  options,
  definitions,
}:
let
  # nixpkgs keeps its services under `nixos/modules/services/…`: asked first,
  # so `services` is never read as a module of ours.
  ownerOf =
    file:
    let
      f = toString file;
      dir = builtins.match ".*/(modules|stacks)/([^/]+)/.*" f;
      id = if dir == null then null else builtins.elemAt dir 1;
    in
    if lib.hasInfix "/nixos/modules/" f || lib.hasInfix "/nixos/lib/" f then
      "os"
    else if id == "daedalus" || lib.hasInfix "/nix/platform/" f || lib.hasInfix "/nix/lib/" f then
      "daedalus"
    else if id != null && definitions ? ${id} then
      "module:${id}"
    else
      "host";
  # What a definition says once its conditions are unwrapped.
  bodies =
    v:
    let
      t = v._type or null;
    in
    if t == "if" || t == "override" || t == "order" then
      bodies v.content
    else if t == "merge" then
      lib.concatMap bodies v.contents
    else
      [ v ];
  # Entry name -> its owner. A file that says what the entry runs (`main`)
  # owns it before one that only adds to it: a module that hands the
  # controller an address does not own the controller. A service the
  # operating system writes and one module alone sets up is that module's.
  owners =
    main: option:
    let
      rows = lib.concatMap (
        d:
        lib.mapAttrsToList (name: v: {
          inherit name;
          owner = ownerOf d.file;
          main = lib.any main (bodies v);
        }) d.value
      ) (option.definitionsWithLocations or [ ]);
      pick =
        of:
        let
          names = l: lib.unique (map (r: r.owner) l);
          mains = names (lib.filter (r: r.main) of);
          all = names of;
          first = if mains == [ ] then all else mains;
          modules = lib.filter (lib.hasPrefix "module:") all;
        in
        if first == [ "os" ] && lib.length modules == 1 then
          lib.head modules
        else if lib.length first == 1 then
          lib.head first
        else if lib.elem "daedalus" first then
          "daedalus"
        else
          "host";
    in
    lib.filterAttrs (_: o: o != "host") (lib.mapAttrs (_: pick) (lib.groupBy (r: r.name) rows));

  apps = lib.attrNames (config.fleet.apps or { });
  appOf = name: if name != null && lib.elem name apps then "app:${name}" else null;
  first = lib.findFirst (o: o != null) null;

  declared = owners (c: c ? image) options.virtualisation.oci-containers.containers;
  containers = lib.mapAttrs (
    name: _:
    first [
      (appOf (between "app-" "" name))
      (declared.${name} or null)
    ]
  ) config.virtualisation.oci-containers.containers;

  entries = option: owners (_: true) option;
  families = [
    {
      before = "app-db-";
      after = "-bootstrap";
      from = entries (options.fleet.appDatabases or { });
    }
    {
      before = "sso-";
      after = "-env-render";
      from = entries (options.fleet.ssoClients or { });
    }
    {
      before = "litellm-key-";
      after = "-render";
      from = entries (options.fleet.services.gatewayClients or { });
    }
  ];
  between =
    before: after: name:
    if
      lib.hasPrefix before name
      && lib.hasSuffix after name
      && lib.stringLength name > lib.stringLength before + lib.stringLength after
    then
      lib.removeSuffix after (lib.removePrefix before name)
    else
      null;
  ofFamily =
    name:
    first (
      map (
        f:
        let
          entry = between f.before f.after name;
        in
        if entry == null then
          null
        else
          first [
            (appOf entry)
            (f.from.${entry} or null)
          ]
      ) families
    );
  # What runs because an own app was deployed.
  deployed = lib.concatMap (app: [
    "app-${app}-deploy"
    "shot-check-${app}"
    "shot-deploy-${app}"
  ]) apps;
  # An own app's glue: its deploy, its scheduled tasks, its secrets, its
  # bucket and its checks.
  ofApp =
    name:
    let
      mine =
        app:
        lib.hasPrefix "app-${app}-" name
        || lib.elem name [
          "garage-${app}-bootstrap"
          "shot-check-${app}"
          "shot-deploy-${app}"
        ];
      # `notes-api` before `notes`.
      hits = lib.sort (a: b: lib.stringLength a > lib.stringLength b) (lib.filter mine apps);
    in
    if hits == [ ] then null else "app:${lib.head hits}";
  # The container's own unit, named by the runtime.
  ofContainer =
    name:
    let
      container = between "podman-" "" name;
    in
    if container == null then null else containers.${container} or null;
  written = owners (
    s:
    s ? script
    || (s ? serviceConfig && lib.any (c: lib.isAttrs c && c ? ExecStart) (bodies s.serviceConfig))
  ) options.systemd.services;
  # What starts a service, and what starts at a sign-in: by the whole name, as
  # it may be called otherwise than the service. The timer NixOS writes for a
  # service's `startAt` is as much whose the service is: left out.
  hasOwn = kind: name: kind != "timer" || (config.systemd.services.${name}.startAt or [ ]) == [ ];
  starters =
    lib.concatMapAttrs
      (
        kind: option:
        lib.mapAttrs' (name: lib.nameValuePair "${name}.${kind}") (
          lib.filterAttrs (name: _: hasOwn kind name) (owners (_: true) option)
        )
      )
      {
        socket = options.systemd.sockets or { };
        timer = options.systemd.timers or { };
        path = options.systemd.paths or { };
        service = options.systemd.user.services or { };
      };
  # An operating-system service one module switches on is that module's.
  switchedOn =
    name:
    let
      by = lib.unique (
        map (d: ownerOf d.file) (options.services.${name}.enable.definitionsWithLocations or [ ])
      );
    in
    if lib.length by == 1 && lib.hasPrefix "module:" (lib.head by) then lib.head by else null;
  units = lib.mapAttrs (
    name: _:
    first [
      (ofContainer name)
      (ofFamily name)
      (ofApp name)
      (if (written.${name} or null) == "os" then switchedOn name else null)
      (written.${name} or null)
    ]
  ) config.systemd.services;
  # Unit -> the directories it says it writes, from the definitions alone: a
  # merged unit would read its script, and one script is this very export.
  words =
    section: key:
    lib.concatMap (v: lib.splitString " " (toString v)) (
      lib.concatMap lib.toList (bodies (section.${key} or [ ]))
    );
  sets = v: lib.filter lib.isAttrs (bodies v);
  said =
    section: read:
    lib.zipAttrsWith (_: lib.concatLists) (
      map (
        d:
        lib.mapAttrs (
          _: v: lib.concatMap read (lib.concatMap (u: sets (u.${section} or { })) (sets v))
        ) d.value
      ) (options.systemd.services.definitionsWithLocations or [ ])
    );
  writes = said "serviceConfig" (
    s:
    map (d: "/var/lib/${d}") (lib.filter (d: d != "") (words s "StateDirectory"))
    ++ map (p: lib.head (lib.splitString ":" (lib.removePrefix "-" p))) (
      words s "ReadWritePaths" ++ words s "BindPaths"
    )
  );
  # What must be mounted for it, which is all some units say of their state.
  needs = said "unitConfig" (s: words s "RequiresMountsFor");
  known = lib.filterAttrs (_: o: o != null);

  # Who decides a setting of the system: the files that give it its value.
  # Two that agree on none of ours are this machine's own configuration.
  setting =
    option:
    let
      by = lib.unique (map (d: ownerOf d.file) (option.definitionsWithLocations or [ ]));
      ours = lib.filter (o: o != "os" && o != "host") by;
    in
    if lib.length ours == 1 then
      lib.head ours
    else if ours != [ ] then
      "daedalus"
    else if lib.elem "host" by then
      "host"
    else
      "os";
  settings =
    lib.optionalAttrs ((config.networking.nameservers or [ ]) != [ ]) {
      dns = setting options.networking.nameservers;
    }
    // lib.optionalAttrs (config.services.openssh.enable or false) {
      ssh = setting options.services.openssh.enable;
    }
    // lib.optionalAttrs (config.services.samba.enable or false) {
      smb = setting options.services.samba.enable;
    }
    // lib.optionalAttrs (config.services.nfs.server.enable or false) {
      nfs = setting options.services.nfs.server.enable;
    };

  # What the firewall lets in, as declared: reading it back from the kernel
  # takes rights the control plane does not have.
  fw = config.networking.firewall or { enable = false; };
  doors =
    interface: rule:
    let
      home = interface != null && interface == (config.fleet.lanInterface or null);
      door = udp: from: to: {
        inherit
          udp
          from
          to
          interface
          home
          ;
      };
    in
    map (p: door false p p) (rule.allowedTCPPorts or [ ])
    ++ map (p: door true p p) (rule.allowedUDPPorts or [ ])
    ++ map (r: door false r.from r.to) (rule.allowedTCPPortRanges or [ ])
    ++ map (r: door true r.from r.to) (rule.allowedUDPPortRanges or [ ]);
  trusted = lib.remove "lo" (fw.trustedInterfaces or [ ]);
  firewall = {
    on = fw.enable;
    # Rules beside these, in the firewall's own language.
    extra = (fw.extraCommands or "") != "" || (fw.extraInputRules or "") != "";
    open =
      doors null fw
      ++ lib.concatLists (lib.mapAttrsToList doors (fw.interfaces or { }))
      ++ lib.concatMap (
        i:
        doors i {
          allowedTCPPortRanges = [
            {
              from = 0;
              to = 65535;
            }
          ];
          allowedUDPPortRanges = [
            {
              from = 0;
              to = 65535;
            }
          ];
        }
      ) trusted;
  };
in
{
  # Service name without its suffix -> owner; a template keeps its `@`.
  units = known units;
  containers = known containers;
  # What runs because an own app was deployed.
  afterDeploy = lib.filter (name: units ? ${name}) deployed;
  # For what this computer has (agent/src/node/inventory/owner.rs).
  inherit settings firewall starters;
  # For copies.nix, and not exported: path -> owner, database -> owner, and
  # what each unit writes and needs mounted.
  inherit writes needs;
  state = known (entries (options.fleet.statePaths or { }));
  databases = known (entries (options.fleet.appDatabases or { }));
  # The modules somebody handed keys to: their vault folders. Never a key or its
  # file, only whose they are.
  keys =
    let
      vault = config.fleet.site.moduleVault or null;
      held = lib.filterAttrs (_: type: type == "directory") (builtins.readDir vault);
    in
    if vault == null || !builtins.pathExists vault then
      [ ]
    else
      lib.unique (
        map (id: if id != "daedalus" && definitions ? ${id} then "module:${id}" else "daedalus") (
          lib.attrNames held
        )
      );
  # Names as a person knows them.
  names = lib.mapAttrs (_: def: def.name) (lib.filterAttrs (_: def: def ? name) definitions);
}
