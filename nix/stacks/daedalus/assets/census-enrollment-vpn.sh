# shellcheck shell=bash
# census-enrollment-vpn — the broker's own verdict on wg-easy: reachable,
# patched, its firewall on.
# Set ahead: OPERATOR, RUNTIME_DIR, EDGE (the broker's executable).

PATH="$PATH:/run/wrappers/bin"
if ! timeout 12 runuser -u "$OPERATOR" -- env "XDG_RUNTIME_DIR=$RUNTIME_DIR" \
  podman exec daedalus-vpn "$EDGE" --probe-vpn >/dev/null 2>&1; then
  printf 'vpn-broker\tCheck the enrollment broker, provider API, binding and firewall\n'
  exit 1
fi
