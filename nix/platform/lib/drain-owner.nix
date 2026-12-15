# The new configuration is not a list of members of the OLD namespace.
# In particular, moved and deleted tenants must finish cleanup too.
{ pkgs, name }:
pkgs.writeShellApplication {
  name = "wait-for-owner-members";
  runtimeInputs = [
    pkgs.podman
    pkgs.coreutils
  ];
  text = ''
    owner="${
      assert builtins.match "[a-z][a-z0-9-]*" name != null;
      name
    }"
    deadline=$((SECONDS + 120))
    while (( SECONDS < deadline )); do
      # Empty is a cold start. A failed query is never evidence of absence.
      id=$(podman ps -aq --no-trunc --filter "name=^$owner$")
      [[ -n "$id" ]] || exit 0
      [[ "$id" =~ ^[0-9a-f]{64}$ ]] || exit 2
      snapshot=$(podman ps -aq --no-trunc)
      [[ -n "$snapshot" ]] || continue
      mapfile -t ids <<< "$snapshot"
      # One batch, including stopped containers. If anything vanished
      # between listing and inspection, take another consistent sample.
      if modes=$(podman container inspect --format '{{.HostConfig.NetworkMode}}' "''${ids[@]}"); then
        busy=false
        while IFS= read -r mode; do
          if [[ "$mode" == "container:$id" || "$mode" == "container:$owner" ]]; then
            busy=true
            break
          fi
        done <<< "$modes"
        if [[ "$busy" == false ]]; then
          [[ "$(podman ps -aq --no-trunc --filter "name=^$owner$")" == "$id" ]] && exit 0
        fi
      fi
      sleep 1
    done
    echo "Could not confirm that $owner's old namespace drained" >&2
    exit 2
  '';
}
