# `nix run .#prove-images -- /etc/nixos .`: what this server has proven, into
# nix/tested/images.json. `podman` is the server's own, not pinned here.
{
  writeShellApplication,
  coreutils,
  curl,
  diffutils,
  gawk,
  git,
  gnugrep,
  gnused,
  jq,
}:
writeShellApplication {
  name = "prove-images";
  runtimeInputs = [
    coreutils
    curl
    diffutils
    gawk
    git
    gnugrep
    gnused
    jq
  ];
  text = builtins.readFile ../tested/prove.sh;
}
