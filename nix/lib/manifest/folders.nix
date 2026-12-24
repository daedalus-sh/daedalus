# The words of a manifest's folders. `folder` is a folder's name, or a part of
# it (`config/data`); a resource without one is named by its own key.
{ lib }:
rec {
  folderName = key: r: r.folder or key;
  ownName = name: lib.head (lib.splitString "/" name);
  # folder -> what the manifest says of it, once, however many of its parts
  # it names.
  folders =
    m:
    lib.mapAttrs' (key: r: lib.nameValuePair (ownName (folderName key r)) r) (
      lib.filterAttrs (_: r: r ? kind) m.resources
    );
}
