# Project ownership from option provenance, never from a container's name.
# Do not copy option values (in particular secret paths) into the export.
{ lib }:
{ config, options, ... }:
let
  owner =
    file:
    let
      match = builtins.match ".*/(modules|stacks)/([^/]+)/.*" file;
    in
    if match == null then null else builtins.elemAt match 1;
  collect =
    option: predicate:
    lib.concatMap (
      d:
      let
        module = owner d.file;
      in
      lib.optionals (module != null) (
        lib.concatMap (name: lib.optional (predicate d.value.${name}) { inherit module name; }) (
          builtins.attrNames d.value
        )
      )
    ) option.definitionsWithLocations;
  all = option: collect option (_: true);
  f = options.fleet;
  runs = collect options.virtualisation.oci-containers.containers (v: v ? image);
  owners = lib.mapAttrs (
    name: entries:
    let
      ids = lib.unique (map (e: e.module) entries);
    in
    if lib.length ids != 1 then throw "conflicting owners for ${name}" else builtins.head ids
  ) (lib.groupBy (r: r.name) runs);
  byModule = rows: id: lib.unique (map (r: r.name) (lib.filter (r: r.module == id) rows));
  resources = all f.statePaths;
  web = all f.webApps;
  db = all f.appDatabases;
  clients = all f.ssoClients;
  slots = all options.sops.secrets;
  units = all options.systemd.services;
  containers = config.virtualisation.oci-containers.containers;
  missing = lib.subtractLists (builtins.attrNames owners) (builtins.attrNames containers);
in
{
  version = 1;
  inherit missing;
  modules = lib.mapAttrs (id: cfg: {
    enabled = cfg.enable;
    runs = lib.genAttrs (byModule runs id) (name: {
      inherit (containers.${name}) dependsOn;
      logUnit = "podman-${name}.service";
    });
    services = byModule web id;
    registrations = byModule clients id;
    databases = byModule db id;
    secretSlots = byModule slots id;
    unitContributions = byModule units id;
    state = map (p: lib.removePrefix "${config.fleet.stateRoot}/" p) (byModule resources id);
  }) config.fleet.modules;
}
