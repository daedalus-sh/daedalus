# shellcheck shell=bash
# Generate the token the gateway presents at an upstream MCP server, once.
# Parameters, from each wrapper that reads this body (daedalus-mcp.nix here,
# and the host's own): FILE, OWNER, GROUP, VAR, PREFIX, and MODE when more than
# its owner reads it.
#
# Ensure-exists, never rewritten: rotating a live token needs both containers
# restarted, and that is an operator's act.

[ -s "$FILE" ] && exit 0

DIR=$(dirname "$FILE")
[ -d "$DIR" ] || install -d -m 0700 -o "$OWNER" -g "$GROUP" "$DIR"
umask 077
TMP=$(mktemp "$FILE.XXXXXX")
printf '%s=%s_%s\n' "$VAR" "$PREFIX" "$(openssl rand -hex 32)" >"$TMP"
chown "$OWNER:$GROUP" "$TMP"
chmod "${MODE:-0600}" "$TMP"
mv "$TMP" "$FILE"
