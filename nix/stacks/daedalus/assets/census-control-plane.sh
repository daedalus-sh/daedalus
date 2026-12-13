# census-control-plane — the control plane answers: its health route says
# ok, its MCP door answers (401 to a caller with no token is the door
# working), and no build or Apply has been running for longer than any
# finishes in.
# Set ahead: HOST, LAN_IP, BUILD_MAX_MIN, APPLY_MAX_MIN.

bad=0
health=$(curl -sk --connect-timeout 4 --max-time 15 --resolve "$HOST:443:$LAN_IP" \
  "https://$HOST/api/healthz" || true)
if [ "$(printf '%s' "$health" | jq -r '.status // empty' 2>/dev/null || true)" != ok ]; then
  printf 'healthz\tanswered "%s"\n' "$(printf '%s' "$health" | head -c 120)"
  bad=1
fi

code=$(curl -sk -o /dev/null -w '%{http_code}' --connect-timeout 4 --max-time 15 \
  --resolve "$HOST:443:$LAN_IP" -X POST "https://$HOST/mcp" || true)
if [ "$code" != 401 ]; then
  printf 'mcp\tanswered %s to a call with no token, not 401\n' "${code:-nothing}"
  bad=1
fi

now=$(date +%s)
stuck() {
  local pattern=$1 max=$2 kind=$3 unit since
  for unit in $(systemctl list-units --plain --no-legend --state=active "$pattern" | awk '{ print $1 }'); do
    since=$(systemctl show --timestamp=unix -p ActiveEnterTimestamp --value "$unit" | tr -d '@')
    [ -n "$since" ] || continue
    if [ $(((now - since) / 60)) -ge "$max" ]; then
      printf '%s:%s\trunning for %s min\n' "$kind" "$unit" $(((now - since) / 60))
      bad=1
    fi
  done
}
stuck 'daedalus-build@*.service' "$BUILD_MAX_MIN" build
stuck 'daedalus-apply@*.service' "$APPLY_MAX_MIN" apply

exit "$bad"
