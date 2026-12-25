# The versions a server has proven (nix/tested/images.json, written by
# `nix run .#prove-images`), each as a host's own lock names it. The sizes and
# the versions before are the agent's to read (agent/src/node/containers/tested.rs).
{ lib }:
source:
let
  pin = builtins.intersectAttrs (lib.genAttrs [ "repository" "tag" "digest" ] (_: null));
in
import ./image-lock.nix { inherit lib; } (
  builtins.toJSON {
    managedBy = "daedalus";
    version = 1;
    images = lib.mapAttrs (_: pin) (builtins.fromJSON source).images;
  }
)
