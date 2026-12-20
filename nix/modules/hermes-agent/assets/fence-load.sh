# shellcheck shell=bash
# Load the fence into hermes-agent's own network namespace — the body of
# hermes-agent-fence, concatenated into a writeShellApplication wrapper in
# stacks/hermes-agent/hermes-agent.nix (which prepends `set -euo pipefail`).
#
# Parameters (assigned by the wrapper): RULES4, RULES6 — the nix-generated
# iptables-restore files. Runs as ExecStartPost of podman-hermes-agent and,
# via fence-check.sh, from the re-check timer.
#
# Fail closed: any failure removes the container and fails the caller, because
# an agent without its fence must not keep running.

fail() {
  podman rm -f hermes-agent >/dev/null 2>&1 || true
  echo "hermes-agent fence: $1" >&2
  exit 1
}

key=$(podman inspect hermes-agent --format '{{.NetworkSettings.SandboxKey}}') || fail "no netns"
in_ns() { podman unshare nsenter --net="$key" "$@"; }

in_ns iptables-restore "$RULES4" || fail "iptables-restore"
in_ns ip6tables-restore "$RULES6" || fail "ip6tables-restore"

# Prove it took, rather than trust the exit status of a restore.
[ "$(in_ns iptables -S OUTPUT | sed -n 1p)" = "-P OUTPUT DROP" ] || fail "v4 policy"
[ "$(in_ns ip6tables -S OUTPUT | sed -n 1p)" = "-P OUTPUT DROP" ] || fail "v6 policy"
