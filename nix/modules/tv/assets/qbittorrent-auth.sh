# shellcheck shell=bash
# qbittorrent-auth — make qBittorrent's WebUI authentication match what
# stacks/tv/qbittorrent-auth.nix declares. The body of the wrapper there
# (which prepends `set -euo pipefail`). Runs as root; touches no file of
# qBittorrent's, only its own API (/api/v2/app/setPreferences), which then
# writes qBittorrent.conf itself.
#
# Parameters (from the wrapper): OPERATOR, RUNTIME_DIR, CONTAINER, PORT,
# KEYS (the service-keys env file), PREFS (the JSON of the three keys).
#
# Every call runs `curl` inside the qBittorrent container against
# 127.0.0.1, because the WebUI is reachable only inside gluetun's netns.
# Secrets never reach a command line: the login body and the session cookie
# travel on podman exec's stdin, and jq takes the values from the
# environment.

key() {
  local value
  value=$(grep "^$1=" "$KEYS" | head -1 | cut -d= -f2-)
  if [ -z "$value" ]; then
    echo "qbittorrent-auth: $1 is missing from the service keys" >&2
    exit 3
  fi
  printf '%s' "$value"
}

QBT_USER=$(key QBT_USER)
QBT_PASS=$(key QBT_PASS)
export QBT_USER QBT_PASS

base="http://127.0.0.1:$PORT"

qexec() {
  runuser -u "$OPERATOR" -- env XDG_RUNTIME_DIR="$RUNTIME_DIR" \
    podman exec -i "$CONTAINER" "$@"
}

# The unit starts once the container does, which is before the WebUI
# listens. Any HTTP answer (403 included) means it is up.
up=
for _ in $(seq 1 60); do
  code=$(qexec curl -s -o /dev/null -w '%{http_code}' --max-time 5 \
    "$base/api/v2/app/version" </dev/null || true)
  if [ -n "$code" ] && [ "$code" != "000" ]; then
    up=1
    break
  fi
  sleep 2
done
if [ -z "$up" ]; then
  echo "qbittorrent-auth: the WebUI did not answer on :$PORT within 2 minutes" >&2
  exit 1
fi

# Log in. qBittorrent refuses a login whose Referer is not its own host.
# A wrong password exits 3, which the unit does not restart on: qBittorrent
# bans the source address after five failed logins, and that address is the
# loopback every netns tenant shares.
headers=$(jq -rn '"username=\(env.QBT_USER | @uri)&password=\(env.QBT_PASS | @uri)"' |
  qexec curl -s -o /dev/null -D - --max-time 10 \
    -H "Referer: $base" --data-binary @- "$base/api/v2/auth/login")
status=$(printf '%s\n' "$headers" | head -1 | cut -d' ' -f2)
cookie=$(printf '%s\n' "$headers" | tr -d '\r' |
  sed -n 's/^[Ss]et-[Cc]ookie: *\([A-Za-z_]*SID[A-Za-z0-9_]*=[^;]*\).*/\1/p' | head -1)
if [ -z "$cookie" ]; then
  echo "qbittorrent-auth: login refused (HTTP $status); QBT_USER/QBT_PASS do not match qBittorrent" >&2
  exit 3
fi

current() {
  printf 'Cookie: %s\n' "$cookie" |
    qexec curl -sf --max-time 10 -H @- "$base/api/v2/app/preferences" |
    jq -c '{bypass_local_auth, bypass_auth_subnet_whitelist_enabled, bypass_auth_subnet_whitelist}'
}

want=$(printf '%s' "$PREFS" | jq -cS .)
have=$(current | jq -cS .)
if [ "$have" = "$want" ]; then
  echo "qbittorrent-auth: already converged: $want"
  exit 0
fi

echo "qbittorrent-auth: was $have"
printf 'Cookie: %s\n' "$cookie" |
  qexec curl -sf --max-time 10 -o /dev/null -H @- -H "Referer: $base" \
    --data-urlencode "json=$want" "$base/api/v2/app/setPreferences"

have=$(current | jq -cS .)
if [ "$have" != "$want" ]; then
  echo "qbittorrent-auth: set, but qBittorrent reads back $have" >&2
  exit 1
fi
echo "qbittorrent-auth: now $have"
