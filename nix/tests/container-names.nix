# No file of the catalog names a container of another app (container-names.sh).
# Whose each container is comes from a host with the whole catalog on.
{ pkgs, host }:
let
  inherit (pkgs) lib;
  ofModules = lib.filterAttrs (
    _: owner: lib.hasPrefix "module:" owner && owner != "module:daedalus"
  ) host.config.fleet.export.domains.ownership.data.containers;
  owners = pkgs.writeText "owners.json" (
    builtins.toJSON (lib.mapAttrs (_: lib.removePrefix "module:") ofModules)
  );
  # One line for each way to name another's container.
  bad = pkgs.writeTextDir "ryot/module.json" (
    builtins.toJSON {
      needs.films = {
        module = "tv";
      };
      runs.ryot = {
        dependsOn = [ "radarr" ];
        environment.LOGS = "http://alloy:4317";
      };
    }
  );
  code = pkgs.writeTextDir "ryot/ryot.nix" ''
    # http://pg:5432 is only said here
    url = "http://litellm:4000/v1";
    after = [ "podman-prometheus.service" ];
    fleet.networkRuns.searxng.attachments = [ ];
    readers = [
      "seerr"
    ];
    at = offers.registry.run;
  '';
in
assert ofModules ? pg && ofModules ? radarr;
pkgs.runCommand "container-names" { nativeBuildInputs = [ pkgs.jq ]; } ''
  bash ${./container-names.sh} ${../modules} ${owners}
  mkdir -p bad/ryot
  cp ${bad}/ryot/* ${code}/ryot/* bad/ryot/
  bash ${./container-names.sh} bad ${owners} >said && exit 1
  for name in radarr alloy litellm prometheus searxng seerr offers.registry "the app tv"; do
    grep -qF "$name" said || { echo "not refused: $name"; exit 1; }
  done
  [ "$(wc -l <said)" = 8 ] || { cat said; exit 1; }
  touch $out
''
