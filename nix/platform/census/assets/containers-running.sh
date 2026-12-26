# containers-running — every container the box declares is in `podman ps`
# of the user that runs it. A unit can be green with no container behind it
# (every container unit is a oneshot), so the unit's state is only detail.
# Set ahead: DECLARED (a JSON file of [{ name, user }]).

PATH="$PATH:/run/wrappers/bin"
# podman does not start in a folder its user cannot enter.
cd /

running=$(mktemp)
trap 'rm -f "$running"' EXIT

for user in $(jq -r '[.[].user] | unique[]' "$DECLARED"); do
  if [ "$user" = root ]; then
    podman ps --format '{{.Names}}' >>"$running"
  else
    uid=$(id -u "$user")
    runuser -u "$user" -- env XDG_RUNTIME_DIR="/run/user/$uid" \
      podman ps --format '{{.Names}}' >>"$running"
  fi
done

missing=0
for name in $(jq -r '.[].name' "$DECLARED"); do
  if ! grep -qxF "$name" "$running"; then
    state=$(systemctl is-active "podman-$name.service" 2>/dev/null || true)
    printf '%s\tunit %s\n' "$name" "$state"
    missing=1
  fi
done
exit "$missing"
