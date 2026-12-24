# Bulk data roots — where the large things live, by name.
#
# Two kinds of storage back a stack, and they are deliberately different
# places. STATE is `fleet.stateRoot`: small, hot, snapshotted every 15
# minutes and mirrored to a second pool — configs, SQLite files, databases.
# DATA is this: large, cold, on the big pool, snapshotted slowly or not at
# all — a media library, a photo archive, a game's backup tarballs.
#
# DECLARED here with NO defaults, DEFINED by the host
# (site/storage.json). An app's folder is not found here: it is where
# `fleet.places` says (places.nix), and a host builds those from these roots.
#
# Nothing here mounts anything. A root that is a ZFS dataset gets its mount
# from `fleet.zfs.datasets`; the container units pick up RequiresMountsFor
# from their volume strings (platform/podman.nix) either way.
{ lib, ... }:

{
  options.fleet.data = lib.mkOption {
    type = lib.types.attrsOf lib.types.str;
    example = lib.literalExpression ''
      {
        tv = "/tank/tv";
        photos = "/tank/photos";
      }
    '';
    description = ''
      Name → absolute path of a bulk-data root that lives outside
      `fleet.stateRoot`. The names are the contract between a stack and the
      host (`tv`, `books`, `photos`, `minecraft`, `shared`); the paths are the
      host's business.
    '';
  };
}
