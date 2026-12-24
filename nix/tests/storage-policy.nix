{ pkgs }:
let
  inherit (pkgs) lib;
  parse = import ../platform/lib/storage-lib.nix { inherit lib; };
  doc = {
    managedBy = "daedalus";
    version = 1;
    roots.demo = "/demo";
    datasets = {
      "pool/data" = {
        mount = "/demo";
        properties.compression = "lz4";
        mountOptions = [ "nofail" ];
      };
      "other/copy".properties.mountpoint = "none";
    };
    replications."pool/data" = {
      target = "other/copy";
      slug = "copy";
    };
    arcMaxBytes = 34359738368;
  };
  read = d: parse (builtins.toJSON d);
  bad = change: !(builtins.tryEval (builtins.deepSeq (read (doc // change)) true)).success;
in
assert
  read doc == {
    data = doc.roots;
    zfs = { inherit (doc) datasets arcMaxBytes; };
    backup = { inherit (doc) replications; };
  };
assert
  (read {
    managedBy = "daedalus";
    version = 1;
    roots = { };
    datasets = { };
    replications = { };
  }).zfs.arcMaxBytes == null;
assert lib.all bad [
  { roots.demo = "relative"; }
  { arcMaxBytes = 0; }
  { arcMaxBytes = null; }
  { unknown = 1; }
  {
    datasets.demo.properties._type = "override";
    replications = { };
  }
  {
    datasets.demo.mountOptions = "nofail";
    replications = { };
  }
  {
    datasets.demo.typo = "none";
    replications = { };
  }
  {
    replications."pool/data" = {
      target = "missing";
      slug = "x";
    };
  }
  {
    replications."pool/data" = {
      target = "pool/data";
      slug = "x";
    };
  }
];
pkgs.runCommand "storage-policy" { } "touch $out"
