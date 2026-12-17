# Complement Gluetun's own routing and kill switch. Only the local links
# are managed here. A reader is allowed its own TCP port on its own link.
{ pkgs }:
{
  name,
  networks,
  inbound,
  outbound,
  tenants,
  runtimeDrain ? false,
}:
let
  inherit (pkgs) lib;
  inherit (import ./fence.nix { inherit pkgs; }) lifecycle peerRule;
  input = map (peerRule "saddr") inbound;
  output = map (peerRule "daddr") outbound;
  # One transaction that replaces whatever table is loaded, so the load
  # runs again in a live owner (the fence unit below) with no open window.
  rules = pkgs.writeText "vpn-local.nft" ''
    add table inet exit_local
    flush table inet exit_local
    table inet exit_local {
      chain input {
        type filter hook input priority -5; policy accept;
        # Rootless publication reaches the owner's own IP over lo.
        iifname lo accept
        ct state established,related accept
        ${lib.concatStringsSep "\n" input}
        iifname "eth*" drop
      }
      chain output {
        type filter hook output priority -5; policy accept;
        oifname lo accept
        ct state established,related accept
        ${lib.concatStringsSep "\n" output}
        oifname "eth*" ip daddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16 } reject
      }
    }
  '';
  load = pkgs.writeShellApplication {
    name = "admit-vpn-tenants";
    runtimeInputs = [
      pkgs.podman
      pkgs.util-linux
      pkgs.nftables
      pkgs.jq
      pkgs.coreutils
    ];
    text = ''
      owner="${
        assert builtins.match "[a-z][a-z0-9-]*" name != null;
        name
      }"
      identity() {
        podman inspect --format '{{.Id}} {{.State.Running}} {{.NetworkSettings.SandboxKey}}' "$owner"
      }
      before=$(identity)
      read -r id running key <<< "$before"
      [[ -n "$id" && "$running" == true && -e "$key" && ! "$key" -ef /proc/self/ns/net ]]
      podman inspect --format '{{json .NetworkSettings.Networks}}' "$owner" |
        jq -e --argjson expected ${lib.escapeShellArg (builtins.toJSON networks)} \
          'with_entries(.value = .value.IPAddress) == $expected' >/dev/null
      inside() { podman unshare nsenter --net="$key" nft "$@"; }
      inside -f ${rules}
      deadline=$((SECONDS + 90))
      until podman exec "$owner" wget -t 1 -q -T 2 -O - http://127.0.0.1:9999/ >/dev/null; do
        (( SECONDS < deadline )) || exit 2
        sleep 1
      done
      inside -j list table inet exit_local | jq -e '
        ([.nftables[].chain? | select(. != null) | .hook] | sort) == ["input","output"]
        and ([.nftables[].rule? | select(. != null)] | length) == ${
          toString (6 + lib.length input + lib.length output)
        }
      ' >/dev/null
      [[ $(identity) == "$before" ]]
    '';
  };
in
{
  inherit load;
}
// lifecycle {
  inherit
    name
    tenants
    load
    runtimeDrain
    ;
}
