# Where each service keeps what it must not lose, and which dataset that is
# on. The controller joins it with the host's own reading of the newest
# snapshot and mirror (`system.json`) and answers when each was last copied.
#
# A place is a path the service can write: its state paths, its containers'
# writable mounts and its units' own directories. A database or a bucket is
# where the module that provides the role keeps it. Paths and dataset names
# only: nothing is read.
{ lib }:
{
  config,
  # ownership.nix's whole answer.
  ownership,
  # Role -> the module that provides it, or null.
  provider,
}:
let
  under = dir: path: path == dir || lib.hasPrefix (if dir == "/" then "/" else dir + "/") path;
  # What a restart empties, and what the configuration itself puts there.
  passing = [
    "/dev"
    "/etc"
    "/nix/store"
    "/proc"
    "/run"
    "/sys"
    "/tmp"
    "/var/log"
    "/var/run"
  ];
  keeps = path: lib.hasPrefix "/" path && !(lib.any (dir: under dir path) passing);

  mounts = lib.sort (a: b: lib.stringLength a > lib.stringLength b) (
    lib.attrNames config.fileSystems
  );
  datasetOf =
    path:
    let
      fs = config.fileSystems.${lib.findFirst (m: under m path) "/" mounts} or { };
    in
    if (fs.fsType or null) == "zfs" then fs.device else null;
  roots = lib.filter (r: r != null) (lib.attrValues (config.fleet.data or { }));
  whatOf = path: if lib.any (root: under root path) roots then "library" else "files";

  # `source:target:options`; a named volume is the runtime's, not a path.
  mounted =
    name:
    lib.concatMap (
      v:
      let
        parts = lib.splitString ":" v;
        options = lib.splitString "," (lib.concatStringsSep "," (lib.drop 2 parts));
      in
      lib.optional (keeps (lib.head parts) && !(lib.elem "ro" options)) (lib.head parts)
    ) (config.virtualisation.oci-containers.containers.${name}.volumes or [ ]);

  rows = of: owner: lib.attrNames (lib.filterAttrs (_: o: o == owner) of);
  pathsOf =
    owner:
    let
      # What an app's deploy notes down is about the deploy, not the app's.
      units = lib.optionals (!lib.hasPrefix "app:" owner) (rows ownership.units owner);
      said = of: lib.filter keeps (lib.concatMap (name: of.${name} or [ ]) units);
      own =
        lib.filter keeps (rows ownership.state owner)
        ++ lib.concatMap mounted (rows ownership.containers owner)
        ++ said ownership.writes;
    in
    lib.unique (if own == [ ] then said ownership.needs else own);
  # A directory stands for everything below it.
  topmost = paths: lib.filter (p: !lib.any (q: q != p && under q p) paths) paths;
  held =
    what: role:
    map (path: { inherit what path; }) (
      if provider role == null then
        [ ]
      else
        lib.concatMap mounted (rows ownership.containers "module:${provider role}")
    );

  apps = config.fleet.apps or { };
  placesOf =
    owner:
    let
      id = lib.removePrefix "app:" owner;
      isApp = id != owner;
      # An app's database is written by the platform, in the app's name.
      database =
        if isApp then
          ownership.databases ? ${id}
        else
          lib.any (name: !apps ? ${name}) (rows ownership.databases owner);
      objects = isApp && (apps.${id}.objectStorage.enable or false);
      all =
        map (path: {
          inherit path;
          what = whatOf path;
        }) (topmost (pathsOf owner))
        ++ lib.optionals database (held "database" "database")
        ++ lib.optionals objects (held "objects" "object-storage");
      groups = lib.groupBy (p: "${p.what} ${toString (datasetOf p.path)}") all;
    in
    lib.mapAttrsToList (_: of: {
      inherit (lib.head of) what;
      dataset = datasetOf (lib.head of).path;
      paths = lib.sort lib.lessThan (lib.unique (map (p: p.path) of));
    }) groups;
  owners = lib.unique (
    lib.concatMap lib.attrValues [
      ownership.units
      ownership.containers
      ownership.state
      ownership.databases
    ]
  );
in
{
  services = lib.genAttrs (lib.filter (o: o != "os") owners) placesOf;
}
