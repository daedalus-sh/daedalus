# shellcheck shell=bash
# matrix-secrets — the body of the wrapper in stacks/matrix/matrix.nix (which
# prepends `set -euo pipefail` and the parameters). Runs as root, before each
# of the stack's containers (PartOf them, so a restart re-renders).
#
# Parameters: SECRETS_DIR, RUN_DIR, SYNAPSE_DB_ENV, BRIDGE_DB_ENV,
# LINKEDIN_DB_ENV, DB_HOST, DB_PORT, SERVER_NAME, WHATSAPP_REGISTRATION,
# LINKEDIN_REGISTRATION, DOUBLEPUPPET_REGISTRATION, BRIDGE_CONFIG,
# LINKEDIN_CONFIG (store templates), SYNAPSE_OWNER, BRIDGE_OWNER,
# LINKEDIN_OWNER (host uids), OPERATOR_USER, OPERATOR_GROUP.
#
# 1. Mint every missing value into $SECRETS_DIR/secrets.env, once. Nothing
#    here is ever typed by a person; deleting a line rotates that value.
# 2. Render each consumer's files under $RUN_DIR (tmpfs), owned by the uid
#    that reads them. Values travel through the environment into jq
#    ($ENV), never through an argument list.

umask 077
install -d -m 0700 -o root -g root "$SECRETS_DIR"
store=$SECRETS_DIR/secrets.env
touch "$store"
chmod 0600 "$store"

names="AS_TOKEN HS_TOKEN DP_AS_TOKEN DP_HS_TOKEN SENDER_LOCALPART DP_SENDER_LOCALPART
REGISTRATION_SHARED_SECRET MACAROON_SECRET_KEY FORM_SECRET PROVISIONING_SECRET
PICKLE_KEY OPERATOR_PASSWORD READER_PASSWORD MCP_TOKEN
LI_AS_TOKEN LI_HS_TOKEN LI_SENDER_LOCALPART LI_PROVISIONING_SECRET LI_PICKLE_KEY
LI_MCP_TOKEN"
for n in $names; do
  grep -q "^$n=" "$store" || printf '%s=%s\n' "$n" "$(openssl rand -hex 32)" >>"$store"
done

get() { # get FILE NAME — one value, refusing an empty one
  local v
  v=$(grep "^$2=" "$1" | head -1 | cut -d= -f2-)
  [ -n "$v" ] || {
    echo "matrix-secrets: $2 is empty or missing in $1" >&2
    exit 1
  }
  printf '%s' "$v"
}

for n in $names; do
  v=$(get "$store" "$n")
  export "$n=$v"
done
SYNAPSE_DB_USER=$(get "$SYNAPSE_DB_ENV" POSTGRES_USER)
SYNAPSE_DB_NAME=$(get "$SYNAPSE_DB_ENV" POSTGRES_DB)
SYNAPSE_DB_PASSWORD=$(get "$SYNAPSE_DB_ENV" POSTGRES_PASSWORD)
BRIDGE_DB_URI="$(get "$BRIDGE_DB_ENV" DATABASE_URL)?sslmode=disable"
LINKEDIN_DB_URI="$(get "$LINKEDIN_DB_ENV" DATABASE_URL)?sslmode=disable"
export SYNAPSE_DB_USER SYNAPSE_DB_NAME SYNAPSE_DB_PASSWORD BRIDGE_DB_URI LINKEDIN_DB_URI DB_HOST DB_PORT SERVER_NAME

install -d -m 0755 -o root -g root "$RUN_DIR"

# render OWNER DIR FILE — stdin to DIR/FILE, 0400, DIR made 0500 for OWNER
render() {
  install -d -m 0500 -o "$1" -g "$1" "$RUN_DIR/$2"
  install -m 0400 -o "$1" -g "$1" /dev/stdin "$RUN_DIR/$2/$3"
}

jq -n '{
  registration_shared_secret: $ENV.REGISTRATION_SHARED_SECRET,
  macaroon_secret_key: $ENV.MACAROON_SECRET_KEY,
  form_secret: $ENV.FORM_SECRET,
  database: {
    name: "psycopg2",
    args: {
      user: $ENV.SYNAPSE_DB_USER,
      password: $ENV.SYNAPSE_DB_PASSWORD,
      dbname: $ENV.SYNAPSE_DB_NAME,
      host: $ENV.DB_HOST,
      port: ($ENV.DB_PORT | tonumber),
      cp_min: 2,
      cp_max: 10
    }
  }
}' | render "$SYNAPSE_OWNER" synapse secrets.yaml

jq '.as_token = $ENV.AS_TOKEN | .hs_token = $ENV.HS_TOKEN
    | .sender_localpart = $ENV.SENDER_LOCALPART' \
  "$WHATSAPP_REGISTRATION" | render "$SYNAPSE_OWNER" synapse whatsapp-registration.yaml

jq '.as_token = $ENV.LI_AS_TOKEN | .hs_token = $ENV.LI_HS_TOKEN
    | .sender_localpart = $ENV.LI_SENDER_LOCALPART' \
  "$LINKEDIN_REGISTRATION" | render "$SYNAPSE_OWNER" synapse linkedin-registration.yaml

jq '.as_token = $ENV.DP_AS_TOKEN | .hs_token = $ENV.DP_HS_TOKEN
    | .sender_localpart = $ENV.DP_SENDER_LOCALPART' \
  "$DOUBLEPUPPET_REGISTRATION" | render "$SYNAPSE_OWNER" synapse doublepuppet-registration.yaml

jq '.appservice.as_token = $ENV.AS_TOKEN | .appservice.hs_token = $ENV.HS_TOKEN
    | .database.uri = $ENV.BRIDGE_DB_URI
    | .provisioning.shared_secret = $ENV.PROVISIONING_SECRET
    | .encryption.pickle_key = $ENV.PICKLE_KEY
    | .double_puppet.secrets = {($ENV.SERVER_NAME): ("as_token:" + $ENV.DP_AS_TOKEN)}' \
  "$BRIDGE_CONFIG" | render "$BRIDGE_OWNER" whatsapp config.yaml

jq '.appservice.as_token = $ENV.LI_AS_TOKEN | .appservice.hs_token = $ENV.LI_HS_TOKEN
    | .database.uri = $ENV.LINKEDIN_DB_URI
    | .provisioning.shared_secret = $ENV.LI_PROVISIONING_SECRET
    | .encryption.pickle_key = $ENV.LI_PICKLE_KEY
    | .double_puppet.secrets = {($ENV.SERVER_NAME): ("as_token:" + $ENV.DP_AS_TOKEN)}' \
  "$LINKEDIN_CONFIG" | render "$LINKEDIN_OWNER" linkedin config.yaml

# matrix-status's --env-file: podman reads it as the operator, before the
# user namespace, so it is the operator's (as every rendered env file).
install -m 0400 -o "$OPERATOR_USER" -g "$OPERATOR_GROUP" /dev/stdin "$RUN_DIR/status.env" <<EOF
OPERATOR_PASSWORD=$OPERATOR_PASSWORD
READER_PASSWORD=$READER_PASSWORD
PROVISIONING_SECRET=$PROVISIONING_SECRET
LINKEDIN_PROVISIONING_SECRET=$LI_PROVISIONING_SECRET
REGISTRATION_SHARED_SECRET=$REGISTRATION_SHARED_SECRET
EOF

# Each MCP instance's --env-file: the reader's password and the bearer
# litellm presents to that instance (litellm's own copies are rendered by
# matrix-mcp-litellm-token). One token per instance, so a key granted one
# network holds nothing that opens the other.
install -m 0400 -o "$OPERATOR_USER" -g "$OPERATOR_GROUP" /dev/stdin "$RUN_DIR/mcp.env" <<EOF2
MATRIX_PASSWORD=$READER_PASSWORD
MCP_TOKEN=$MCP_TOKEN
EOF2
install -m 0400 -o "$OPERATOR_USER" -g "$OPERATOR_GROUP" /dev/stdin "$RUN_DIR/mcp-linkedin.env" <<EOF3
MATRIX_PASSWORD=$READER_PASSWORD
MCP_TOKEN=$LI_MCP_TOKEN
EOF3
