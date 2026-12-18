# The module pages this box's UI is built with (D19, wave 6.6.3), by module
# id: the engine's in nix/modules/<id>/page/ (or nix/stacks/<id>/page/), the
# host's in its config's modules/<id>/page/ (fleet.daedalus.modulePages, from
# lib.mkHost). Both UI builds read it: the app's image (daedalus.nix) and the
# browser bundle the controller serves (controller.nix), so the two never
# carry different pages.
{ lib, config }:
let
  pagesUnder =
    root:
    lib.mapAttrs (id: _: root + "/${id}/page") (
      lib.filterAttrs (id: kind: kind == "directory" && builtins.pathExists (root + "/${id}/page")) (
        builtins.readDir root
      )
    );
in
pagesUnder ../../modules // pagesUnder ../../stacks // config.fleet.daedalus.modulePages
