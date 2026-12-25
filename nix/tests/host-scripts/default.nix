# The host agents (nix/stacks/daedalus/host/*.sh) run for real, in the build
# sandbox, against temp git repositories. test.sh has the cases.
{ pkgs }:
assert import ./registry.nix { inherit (pkgs) lib; };
pkgs.runCommand "host-scripts"
  {
    nativeBuildInputs = [
      pkgs.bash
      pkgs.coreutils
      pkgs.diffutils
      pkgs.findutils
      pkgs.gawk
      pkgs.git
      pkgs.gnugrep
      pkgs.gnused
      pkgs.jq
      pkgs.util-linux
    ];
    HOST = ../../stacks/daedalus/host;
    RUNNER = ../../platform/runner/nixos.sh;
    NIX = ../..;
    # The real renderer's bytes, from the controller-core parity fixture.
    NODES_FIXTURE = ../../../agent/controller-core/src/nodes_file/resolve.json;
  }
  ''
    bash ${./test.sh}
    touch $out
  ''
