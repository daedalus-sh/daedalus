{ pkgs }:
let
  inherit (pkgs) lib;
  parse = import ../platform/lib/image-lock.nix { inherit lib; };
  digest = "sha256:" + lib.concatStrings (lib.replicate 64 "e");
  pin = {
    repository = "registry.example:5000/demo";
    tag = "v1";
    inherit digest;
  };
  read =
    p:
    parse (
      builtins.toJSON {
        managedBy = "daedalus";
        version = 1;
        images.demo = p;
      }
    );
in
assert (read pin).demo == "registry.example:5000/demo:v1@${digest}";
assert lib.all (edit: !(builtins.tryEval (read (pin // edit))).success) [
  { digest = "sha256:123"; }
  { tag = "bad:tag"; }
  { repository = "repo@digest"; }
  { extra = true; }
];
pkgs.runCommand "image-lock" { } "touch $out"
