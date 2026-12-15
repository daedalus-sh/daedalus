# Typed path exceptions have no user-defined precedence. A path may be
# reused across entrypoints or disjoint methods, never by competing rules.
{ lib }:
files:
let
  routers = lib.concatLists (
    lib.mapAttrsToList (
      file: spec:
      lib.mapAttrsToList (id: route: {
        inherit file id route;
        inherit (spec) reach;
        host = lib.toLower (lib.removeSuffix "." spec.hostname);
      }) spec.routes
    ) files
  );
  claims = lib.concatMap (
    r:
    map (
      path:
      r
      // {
        inherit path;
        prefix = r.route.path == null;
      }
    ) (if r.route.path == null then r.route.prefixes else [ r.route.path ])
  ) routers;
  matches =
    a: b:
    a.host == b.host
    && a.reach == b.reach
    && (a.route.method == null || b.route.method == null || a.route.method == b.route.method)
    && (
      a.path == b.path
      || (a.prefix && lib.hasPrefix a.path b.path)
      || (b.prefix && lib.hasPrefix b.path a.path)
    );
in
map (r: {
  assertion = lib.count (other: other.id == r.id) routers == 1;
  message = "httpPaths.${r.file}: duplicate router ${r.id}";
}) routers
++ map (r: {
  assertion = lib.count (matches r) claims == 1;
  message = "httpPaths.${r.file}.${r.id}: ambiguous path ${r.path} on ${r.host} (${r.reach})";
}) claims
