# A secret an app has made for it (lib/plan/assets/made-secret.sh): the script
# run in the sandbox (made-secret.sh), and a real host's app that asks it at
# every start, for as long as it takes. Naming that start builds the script,
# which is when shellcheck reads it.
{ pkgs, host }:
let
  inherit (host) config;
  ryot = config.systemd.services.podman-ryot;
  first = pkgs.lib.head (pkgs.lib.splitString "\n" ryot.preStart);
in
assert pkgs.lib.hasSuffix "/bin/ryot-admin-is-here" first;
assert ryot.unitConfig.StartLimitIntervalSec == 0;
assert ryot.serviceConfig.User == config.fleet.operator.user;
assert !(config.systemd.services ? ryot-admin);
assert pkgs.lib.elem "${config.fleet.machineState}/ryot/admin.env"
  config.virtualisation.oci-containers.containers.ryot.environmentFiles;
pkgs.runCommand "made-secret"
  {
    nativeBuildInputs = [
      pkgs.openssl
      pkgs.util-linux
    ];
  }
  ''
    grep -q "FILE=${config.fleet.machineState}/ryot/admin.env" ${first}
    bash ${./made-secret.sh} ${../lib/plan/assets/made-secret.sh}
    touch $out
  ''
