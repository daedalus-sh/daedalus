# shellcheck shell=bash
# Mints recyclarr's server API key once, into a dotenv file the container
# reads. Parameters (set by the wrapper): ENV_FILE, OWNER, GROUP.
# Rotate by deleting ENV_FILE and restarting podman-recyclarr.service.

install -d -m 0700 -o "$OWNER" -g "$GROUP" "$(dirname "$ENV_FILE")"
if [ ! -s "$ENV_FILE" ]; then
  key=$(openssl rand -hex 32)
  printf 'RECYCLARR_API_KEY=%s\n' "$key" |
    install -m 0600 -o "$OWNER" -g "$GROUP" /dev/stdin "$ENV_FILE"
fi
