# shellcheck shell=bash
# daedalus-mcp-reseal: rewrites the revoked-token witness from the
# controller's store (mcp-tokens.nix), for a box whose /var/lib is new.
#
# Parameters: those of access-agent.sh.

if [ $# != 0 ]; then
  echo "usage: daedalus-mcp-reseal (no arguments)" >&2
  exit 2
fi
access_agent mcp reseal
