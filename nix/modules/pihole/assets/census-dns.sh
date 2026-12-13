# census-dns — the resolver the house uses answers a name of its own with
# the LAN address (the split-horizon public name) and resolves a name on the
# internet.
# Set ahead: LAN_IP, LOCAL_NAME, OUTSIDE_NAME.

bad=0
local_answer=$(dig +short +time=3 +tries=2 @"$LAN_IP" "$LOCAL_NAME" A 2>&1 || true)
if ! printf '%s\n' "$local_answer" | grep -qxF "$LAN_IP"; then
  printf 'local\t%s answered "%s", not %s\n' "$LOCAL_NAME" "$(printf '%s' "$local_answer" | tr '\n' ' ')" "$LAN_IP"
  bad=1
fi
outside_answer=$(dig +short +time=3 +tries=2 @"$LAN_IP" "$OUTSIDE_NAME" A 2>&1 || true)
if ! printf '%s\n' "$outside_answer" | grep -qE '^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$'; then
  printf 'outside\t%s answered "%s"\n' "$OUTSIDE_NAME" "$(printf '%s' "$outside_answer" | tr '\n' ' ')"
  bad=1
fi
exit "$bad"
