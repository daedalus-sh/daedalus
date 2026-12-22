# shellcheck shell=bash
# census-enrollment-authority — the host's record, the witness and the
# database are all there and agree, read the way the controller's start reads
# them. Behind host/access-agent.sh, with its parameters.

if ! state=$(access_agent first-start check 2>&1) || [ "$state" != ready ]; then
  printf 'enrollment-authority\t%s\n' "$(printf '%s' "$state" | tr '\n\t' '  ' | head -c 300)"
  exit 1
fi
