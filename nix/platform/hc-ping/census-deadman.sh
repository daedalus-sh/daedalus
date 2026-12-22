# census-deadman — no dead-man check is down: every job that pings
# healthchecks has pinged within its period and grace. Asked through the
# proxy with the read-only API key the control plane reads the checks with.
# The key goes to curl in a header file, never on a command line.
# Set ahead: KEY_FILE (a dotenv holding HEALTHCHECKS_API_KEY), HOST, LAN_IP.

header=$(mktemp)
trap 'rm -f "$header"' EXIT
chmod 600 "$header"
key=$(grep -m1 '^HEALTHCHECKS_API_KEY=' "$KEY_FILE" | cut -d= -f2-)
if [ -z "$key" ]; then
  echo "census-deadman: no HEALTHCHECKS_API_KEY in the service keys" >&2
  exit 2
fi
printf 'X-Api-Key: %s\n' "$key" >"$header"
unset key

body=$(curl -sfk --connect-timeout 4 --max-time 20 --resolve "$HOST:443:$LAN_IP" \
  -H "@$header" "https://$HOST/api/v3/checks/")
out=$(printf '%s' "$body" | jq -r '.checks[] | select(.status == "down") | "\(.slug // .name)\tlast ping \(.last_ping // "never")"')

[ -z "$out" ] && exit 0
printf '%s\n' "$out"
exit 1
