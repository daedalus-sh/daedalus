# Translate data only. Host-specific computed paths can still be supplied
# by another module. The existing options own defaults and convergence.
{ lib }:
source:
let
  inherit
    (import ./managed-json.nix { inherit lib; } {
      inherit source;
      file = "storage.json";
      fields = [
        "roots"
        "datasets"
        "replications"
        "arcMaxBytes"
      ];
    })
    fail
    keys
    object
    field
    optional
    ;
  table =
    name: check:
    lib.mapAttrs (
      id: value:
      if id == "" || id == "_type" then fail name "invalid key" else check "${name}.${id}" value
    ) (object name (field name));
  string =
    path: v: if builtins.isString v && v != "" then v else fail path "expected a non-empty string";
  absolute =
    path: v: if lib.hasPrefix "/" (string path v) then v else fail path "expected an absolute path";
  datasets = table "datasets" (
    path: raw:
    let
      d = keys path [ "properties" "mount" "mountOptions" ] raw;
      props = object "${path}.properties" (d.properties or { });
    in
    if props ? _type then
      fail "${path}.properties._type" "reserved key"
    else if
      d ? mountOptions && !(builtins.isList d.mountOptions && lib.all builtins.isString d.mountOptions)
    then
      fail "${path}.mountOptions" "expected a list of strings"
    else
      d
      // {
        properties = lib.mapAttrs (key: string "${path}.properties.${key}") props;
      }
      // lib.optionalAttrs (d ? mount) { mount = absolute "${path}.mount" d.mount; }
  );
  replications = table "replications" (
    path: raw:
    let
      pair = keys path [ "target" "slug" ] raw;
      target = string "${path}.target" (pair.target or null);
    in
    {
      inherit target;
      slug = string "${path}.slug" (pair.slug or null);
    }
  );
  # The ZFS memory cap: a host with no dataset has none to state.
  arc = if datasets == { } then optional "arcMaxBytes" else field "arcMaxBytes";
in
{
  data = table "roots" absolute;
  zfs = {
    inherit datasets;
    arcMaxBytes =
      if (arc == null && datasets == { }) || builtins.isInt arc && arc > 0 then
        arc
      else
        fail "arcMaxBytes" "expected a positive integer";
  };
  backup.replications = lib.mapAttrs (
    src: pair:
    if !(builtins.hasAttr src datasets) then
      fail "replications.${src}" "unknown source"
    else if !(builtins.hasAttr pair.target datasets) || src == pair.target then
      fail "replications.${src}.target" "expected a different, declared dataset"
    else
      pair
  ) replications;
}
