# Where the apps' folders are on this computer. An app's folder has a name, a
# kind and an owner (its module.json), and no path. It is in the Daedalus
# folder (`fleet.stateRoot`):
#
#   apps/<app>/<folder>     what the app keeps
#   cache/<app>/<folder>    what it can make again
#
# unless this computer says here that it is somewhere else.
{ config, lib, ... }:
let
  inherit (config) fleet;
  inherit (import ../lib/manifest/folders.nix { inherit lib; }) folders;
  here = import ../lib/manifest/here.nix { inherit lib fleet; };
in
{
  options.fleet.places = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.attrsOf (
        lib.types.submodule {
          options = {
            at = lib.mkOption {
              type = lib.types.nullOr (lib.types.strMatching "/[^:]*[^:/]");
              default = null;
              example = "/tank/books/library";
              description = "Where it is.";
            };
            disk = lib.mkOption {
              type = lib.types.nullOr (lib.types.strMatching "[A-Za-z0-9][A-Za-z0-9@:._/-]*");
              default = null;
              example = "2f1c6e0a-6a0f-4a86-9d3e-0c8a5b7d1e42";
              description = ''
                The disk it is on, by the ID of its file system
                (`findmnt -no UUID -T <folder>`; a file system without one,
                such as ZFS, by its source). The apps that use the folder
                then wait until this disk is there. The folder is yours to
                make: nothing creates it or changes its owner.
              '';
            };
            owner = lib.mkOption {
              type = lib.types.nullOr (lib.types.strMatching "(person:.+|[a-zA-Z0-9][a-zA-Z0-9_-]*)");
              default = null;
              example = "person:alice";
              description = ''
                Whose it is, where it is not the app's own: another app's ID,
                or `person:` and a name. A person's folder is never created,
                and its owner on disk never changes.
              '';
            };
          };
        }
      )
    );
    default = { };
    example = lib.literalExpression ''
      { calibre-web.calibre-library.at = "/tank/books/library"; }
    '';
    description = "The folders that are not in the Daedalus folder: app, then the folder's name in its module.json.";
  };

  config = {
    _module.args = { inherit (here) appFolder; };
    assertions = lib.concatLists (
      lib.mapAttrsToList (
        id: names:
        lib.mapAttrsToList (name: p: {
          assertion = fleet.moduleDefinitions ? ${id} && folders fleet.moduleDefinitions.${id} ? ${name};
          message = "fleet.places.${id}.${name}: no app has this folder";
        }) names
        ++ lib.mapAttrsToList (name: p: {
          assertion = p.disk == null || p.at != null;
          message = "fleet.places.${id}.${name}: say where the folder is (`at`), not only its disk";
        }) names
      ) fleet.places
    );
  };
}
