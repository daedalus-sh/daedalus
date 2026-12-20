# shellcheck shell=bash
# Re-check the fence — the body of hermes-agent-fence-check, concatenated into
# a writeShellApplication wrapper in stacks/hermes-agent/hermes-agent.nix.
#
# Parameters (assigned by the wrapper): FENCE_LOAD — the fence-load wrapper.
#
# The rules die with the container's network namespace and only the unit's
# ExecStartPost loads them: a hand-run `podman restart` would leave an open
# container behind a green unit. Every minute, with the unit active, look at
# the policy and reload through FENCE_LOAD (which removes the container if the
# reload fails) when it is not DROP. Not running, or the unit not (yet)
# active: nothing to check.

[ "$(systemctl is-active podman-hermes-agent.service)" = active ] || exit 0
[ "$(podman inspect hermes-agent --format '{{.State.Running}}' 2>/dev/null)" = true ] || exit 0
key=$(podman inspect hermes-agent --format '{{.NetworkSettings.SandboxKey}}') || exit 0
first=$(podman unshare nsenter --net="$key" iptables -S OUTPUT | sed -n 1p) || first=
[ "$first" = "-P OUTPUT DROP" ] && exit 0
echo "hermes-agent fence-check: policy is '$first', reloading the fence" >&2
exec "$FENCE_LOAD"
