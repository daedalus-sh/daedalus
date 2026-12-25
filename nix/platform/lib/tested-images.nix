# The versions a server has proven (nix/tested/images.json, written by
# `nix run .#prove-images`), each as a host's own lock names it. The sizes and
# the versions before are the agent's to read (agent/src/node/containers/tested.rs).
{ lib }:
source:
let
  image =
    _:
    {
      repository,
      tag,
      digest,
      ...
    }:
    {
      inherit repository tag digest;
    };
  images = lib.mapAttrs image (builtins.fromJSON source).images;
in
import ./image-lock.nix { inherit lib; } (
  builtins.toJSON {
    managedBy = "daedalus";
    version = 1;
    inherit images;
  }
)
