{
  lib,
  pkgs,
  config,
  distinctBridges,
  memberships,
  bridgeOf,
}:
let
  cfg = config.fleet;
  desired = pkgs.writeText "bridges.json" (
    builtins.toJSON (
      lib.listToAttrs (
        map (
          b:
          lib.nameValuePair "${b}-net" {
            internal = builtins.elem b cfg.internalBridges;
            subnet = cfg.bridgeSubnets.${b} or null;
            members = lib.attrNames (
              lib.filterAttrs (_: specs: builtins.elem b (map bridgeOf specs)) memberships
            );
          }
        ) distinctBridges
      )
    )
  );
  audit = pkgs.writeShellApplication {
    name = "fleet-network-audit";
    runtimeInputs = [
      pkgs.podman
      pkgs.jq
    ];
    text = ''
      pre=false
      case "''${1:-}" in
        --pre-switch) pre=true ;;
        "") ;;
        *) exit 2 ;;
      esac
      listing=$(podman network ls --format '{{.Name}}')
      if [[ -n "$listing" ]]; then
        mapfile -t networks <<< "$listing"
        live=$(podman network inspect "''${networks[@]}")
      else
        live='[]'
      fi
      report=$(jq --slurpfile desired ${desired} --argjson pre "$pre" -f ${./bridge-audit.jq} <<< "$live")
      if [[ "$pre" == false ]] || ! jq -e '.problems == []' >/dev/null <<< "$report"; then
        echo "$report"
      fi
      jq -e '.problems == []' >/dev/null <<< "$report"
    '';
  };
in
{
  environment.systemPackages = [ audit ];
  system.preSwitchChecks.fleet-bridges = ''
    if test -d ${cfg.appsUser.runtimeDir} && test -x /run/current-system/sw/bin/podman; then
      ${pkgs.util-linux}/bin/setpriv --reuid ${cfg.appsUser.user} --regid ${cfg.appsUser.group} --init-groups --inh-caps=-all \
        ${pkgs.coreutils}/bin/env -C / -i HOME=${cfg.appsUser.home} XDG_RUNTIME_DIR=${cfg.appsUser.runtimeDir} PATH=/run/wrappers/bin \
        ${lib.getExe audit} --pre-switch
    fi
  '';
}
