# shellcheck shell=bash
# Block the start until the LiteLLM gateway accepts the agent's key — the body
# of hermes-agent-wait-key, concatenated into a writeShellApplication wrapper
# in stacks/hermes-agent/hermes-agent.nix (ExecStartPre of the container unit).
#
# Parameters (assigned by the wrapper): ENV_FILE — the rendered env file that
# holds LITELLM_API_KEY.
#
# The probe runs inside the litellm container (no host port; python3 is in its
# image). The key travels by value-less `-e` from this shell's environment, so
# it is on no command line and in no log. Any failure retries until the
# deadline (90 x 2 s), then the start fails.

for _ in $(seq 1 90); do
  LITELLM_API_KEY=$(grep -m1 '^LITELLM_API_KEY=' "$ENV_FILE" 2>/dev/null | cut -d= -f2-) || LITELLM_API_KEY=
  if [ -n "$LITELLM_API_KEY" ]; then
    export LITELLM_API_KEY
    podman exec -e LITELLM_API_KEY litellm python3 -c '
import os, sys, urllib.request
req = urllib.request.Request(
    "http://127.0.0.1:4000/v1/models",
    headers={"Authorization": "Bearer " + os.environ["LITELLM_API_KEY"]},
)
try:
    sys.exit(0 if urllib.request.urlopen(req, timeout=5).status == 200 else 1)
except Exception:
    sys.exit(1)
' >/dev/null 2>&1 && exit 0
  fi
  sleep 2
done
echo "hermes-agent: the LiteLLM gateway did not accept the agent's key within ~180s" >&2
exit 1
