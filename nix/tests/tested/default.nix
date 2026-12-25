# The versions a server has proven: how one gets into nix/tested/images.json
# (test.sh), and that NixOS reads the file as it reads a host's own lock.
{ pkgs, host }:
let
  inherit (pkgs) lib;
  read = import ../../platform/lib/tested-images.nix { inherit lib; };
  shipped = read (builtins.readFile ../../tested/images.json);
  digest = "sha256:" + lib.concatStrings (lib.replicate 64 "e");
  entry = {
    repository = "ghcr.io/a/demo";
    tag = "v1";
    inherit digest;
    download.amd64 = 4;
    before = [ ];
  };
  one = e: read (builtins.toJSON { images.demo = e; });
  catalog = import ../../lib/manifest/catalog.nix { inherit lib; } [ ../../modules ];
  public = lib.listToAttrs (
    lib.concatMap (
      m:
      map (c: lib.nameValuePair c.pin c.repository) (
        lib.filter (c: c ? pin && c ? repository) (lib.attrValues (m.manifest.components or { }))
      )
    ) (lib.attrValues catalog)
  );
  inherit (host.config.fleet) images;
  locked = host.config.fleet.site.lockedImages;
in
assert (one entry).demo == "ghcr.io/a/demo:v1@${digest}";
assert lib.all (e: !(builtins.tryEval (one e)).success) [
  (entry // { digest = "sha256:12"; })
  (removeAttrs entry [ "tag" ])
];
# Each is an image a public module names.
assert lib.all (pin: lib.hasPrefix "${public.${pin}}:" shipped.${pin}) (lib.attrNames shipped);
# A host's own choice stands; where it made none, the proven one.
assert lib.all (pin: images.${pin} == locked.${pin} or shipped.${pin}) (lib.attrNames shipped);
assert lib.all (pin: images.${pin} == locked.${pin}) (lib.attrNames locked);
assert lib.any (pin: !(locked ? ${pin})) (lib.attrNames shipped);
pkgs.runCommand "tested"
  {
    nativeBuildInputs = [
      pkgs.gitMinimal
      pkgs.jq
      pkgs.diffutils
      pkgs.gawk
    ];
    PROVE = ../../tested/prove.sh;
    CURL = ./curl.sh;
  }
  ''
    bash ${./test.sh}
    touch $out
  ''
