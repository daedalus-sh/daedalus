# shellcheck shell=bash
# census-enrollment-vpn — the broker's own verdict on wg-easy: reachable,
# patched, its firewall on.
# Set ahead: APPS_USER, APPS_RUNTIME_DIR, EDGE (the broker's executable).

PATH="$PATH:/run/wrappers/bin"
# podman does not start in a folder its user cannot enter.
cd /
if ! timeout 12 runuser -u "$APPS_USER" -- env "XDG_RUNTIME_DIR=$APPS_RUNTIME_DIR" \
  podman exec daedalus-vpn "$EDGE" --probe-vpn >/dev/null 2>&1; then
  printf 'vpn-broker\tCheck the enrollment broker, provider API, binding and firewall\n'
  exit 1
fi
