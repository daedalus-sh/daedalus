# Where each service's state is kept (lib/manifest/copies.nix).
{ lib }:
let
  zfs = device: {
    fsType = "zfs";
    inherit device;
  };
  out = import ../lib/manifest/copies.nix { inherit lib; } {
    config = {
      fileSystems = {
        "/" = zfs "tank/root";
        "/srv/state" = zfs "tank/state";
        "/media" = zfs "pond/media";
        "/boot".fsType = "vfat";
      };
      fleet = {
        data.films = "/media/films";
        apps.notes.objectStorage.enable = true;
      };
      virtualisation.oci-containers.containers = {
        web.volumes = [
          "/srv/state/web/data:/data"
          "/media/films:/films"
          "/srv/state/other:/other:ro"
          "/run/web:/run/web"
          "/nix/store/x-conf:/conf"
          "named:/cache"
        ];
        db.volumes = [ "/srv/state/db:/var/lib/db" ];
        store.volumes = [ "/srv/state/store:/blocks" ];
        app-notes = { };
      };
    };
    ownership = {
      containers = {
        web = "module:web";
        db = "module:db";
        store = "module:store";
        app-notes = "app:notes";
      };
      units = {
        resolver = "module:resolver";
        session = "module:session";
        idle = "module:idle";
        app-notes-deploy = "app:notes";
        clock = "os";
      };
      state = {
        "/srv/state/web" = "module:web";
      };
      databases = {
        notes = "module:platform";
        web = "module:web";
      };
      writes = {
        resolver = [ "/var/lib/resolver" ];
        app-notes-deploy = [ "/var/lib/deploys" ];
      };
      needs.session = [ "/srv/state/session" ];
    };
    provider =
      role:
      {
        database = "db";
        object-storage = "store";
      }
      .${role} or null;
  };
  of = owner: map (p: "${p.what} ${toString p.dataset} ${toString p.paths}") out.services.${owner};
in
# A directory stands for what is below it; read-only and passing mounts keep
# nothing, and a library is told apart from what the service itself writes.
assert
  of "module:web" == [
    "database tank/state /srv/state/db"
    "files tank/state /srv/state/web"
    "library pond/media /media/films"
  ];
# An app's database and files are where their roles' providers keep them, and
# never the platform's own.
assert
  of "app:notes" == [
    "database tank/state /srv/state/db"
    "objects tank/state /srv/state/store"
  ];
assert of "module:platform" == [ ];
# Outside every copied dataset, and said so.
assert of "module:resolver" == [ "files tank/root /var/lib/resolver" ];
assert of "module:session" == [ "files tank/state /srv/state/session" ];
assert of "module:idle" == [ ];
assert !(out.services ? os);
true
