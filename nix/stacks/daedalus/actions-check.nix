# Operator-only comparison. Build explicitly from the locked host. No
# service, timer, web verb, new App permissions or persistent credentials.
{
  config,
  lib,
  pkgs,
  edge,
}:
let
  inherit (import ./daedalus-lib.nix { inherit config lib pkgs; })
    githubAppField
    githubTokenDir
    registryApps
    ;
in
pkgs.writeShellApplication {
  name = "daedalus-check-actions";
  runtimeInputs = with pkgs; [
    coreutils
    jq
    curl
    openssl
    gnused
  ];
  inheritPath = false;
  text = ''
    set +x
    umask 077
    [[ $EUID == 0 && $# == 2 ]] || exit 1
    PEM=${lib.escapeShellArg config.sops.secrets."github-app-pem".path}
    CLIENT_ID=${lib.escapeShellArg (githubAppField "clientId")}
    OWNER=${lib.escapeShellArg (githubAppField "owner")}
    OWNER_ID=${lib.escapeShellArg (toString config.fleet.github.expectedOwnerId)}
    export TMPDIR=/run HOME=/invalid
    ${builtins.readFile ./host/github-lib.sh}
    ${builtins.readFile ./host/github-actions-grant.sh}

    # Read only the minter's binding here. Its directory is never visible
    # to the reader. Require a current primary installation throughout.
    installation_id() {
      jq -er --argjson owner "$OWNER_ID" '
        select(.state=="ok" and .account.id==$owner and (.expiresAt|fromdateiso8601)>now)
        | .installationId | numbers
      ' ${githubTokenDir}/installation.json
    }
    gh_actions_check() {
      local summary
      summary="$(
        ${pkgs.util-linux}/bin/setpriv --reuid="$uid" --regid="$gid" --clear-groups --no-new-privs \
          ${pkgs.bubblewrap}/bin/bwrap --unshare-all --share-net --die-with-parent --new-session \
            --clearenv --ro-bind /nix/store /nix/store --ro-bind /etc/resolv.conf /etc/resolv.conf \
            --ro-bind "$1" /run/actions --dev /dev --proc /proc --chdir / -- \
            ${lib.getExe edge} --check-actions </dev/null
      )" || return 1
      [[ "$(installation_id)" == "$approved" ]] || return 1
      printf '%s\n' "$summary"
    }
    jq -e --arg repo "$1" 'index($repo)!=null' ${pkgs.writeText "registry-names.json" (builtins.toJSON (builtins.attrNames registryApps))} >/dev/null
    approved="$(installation_id)"
    uid="$(id -u ${lib.escapeShellArg config.fleet.operator.user})"
    gid="$(id -g ${lib.escapeShellArg config.fleet.operator.user})"
    [[ $uid != 0 ]]
    # $2 is the immutable ID from the connected app, not a lookup by name.
    gh_actions_with_grant "$1" "$2" "$approved" /run "$uid"
  '';
}
