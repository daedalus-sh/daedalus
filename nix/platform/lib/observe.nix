{ pkgs, plan }:
pkgs.writeShellApplication {
  name = "observe-routed-ipv4";
  runtimeInputs = [
    pkgs.podman
    pkgs.iproute2
    pkgs.nftables
  ];
  text = ''
    exec ${pkgs.python3}/bin/python3 ${./observe.py} ${pkgs.writeText "observed-runs.json" (builtins.toJSON plan)}
  '';
}
