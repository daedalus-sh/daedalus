# The pages each module fronts in the control plane's rail (`faces.pages`),
# as the fact table the controller resolves the rail from (6.6.1), and the
# bindings that must hold across modules before anything is exported:
#
# - a page `<category>/<key>` has exactly one owner, the module that places
#   it and names its probes;
# - a module that joins a page joins one that some definition owns.
#
# Which page is on, off or not offered is the controller's decision, made
# from this table and nothing else (agent/src/service/web/tabs.rs).
{ lib }:
{ definitions, enabled }:
let
  declared = lib.concatLists (
    lib.mapAttrsToList (
      module: def:
      lib.mapAttrsToList (key: p: {
        inherit module;
        page = "${p.category}/${key}";
        join = p.join or false;
      }) (def.faces.pages or { })
    ) definitions
  );
  byPage = lib.groupBy (d: d.page) declared;
  owners = lib.mapAttrs (_: ds: map (d: d.module) (lib.filter (d: !d.join) ds)) byPage;
  errors = lib.concatLists (
    lib.mapAttrsToList (
      page: os:
      lib.optional (os == [ ])
        "${page}: joined by ${
          lib.concatStringsSep ", " (map (d: d.module) byPage.${page})
        } but owned by no module"
      ++ lib.optional (lib.length os > 1) "${page}: owned by ${lib.concatStringsSep " and " os}"
    ) owners
  );
in
{
  inherit errors;
  data = {
    modules = lib.mapAttrs (id: def: {
      inherit (def) kind;
      enabled = enabled id;
      pages = def.faces.pages;
    }) (lib.filterAttrs (_: def: (def.faces.pages or { }) != { }) definitions);
  };
}
