# Shared by status.sh and projects.sh (t3code.nix prepends it to each).
#
# Both talk to the running server over its HTTP API with a READ-ONLY session
# (scope orchestration:read: projects and threads, nothing that acts), minted
# by the CLI and kept in machine state as a curl header file. It is spent on
# the host only and never handed to a container.
#
# Environment, from the unit: T3CODE_HOME, T3CODE_READER (the header file).
: "${T3CODE_HOME:?}" "${T3CODE_READER:?}"

runtime="$T3CODE_HOME/userdata/server-runtime.json"

# The server's own address, as it wrote it at start. Empty when it never ran.
origin() {
  [ -r "$runtime" ] && jq -er '.origin // empty' "$runtime" 2>/dev/null || true
}

# 0 when the server answers as a T3 environment. Any other page (the web
# shell answers 200 for every path) is not an answer.
alive() {
  curl -fsS -m 5 "$1/.well-known/t3/environment" 2>/dev/null |
    jq -e '.serverVersion' >/dev/null 2>&1
}

# GET a JSON route with the reader session; prints the body, fails on a
# non-200. The protocol header is the one the thread routes insist on.
api() {
  curl -fsS -m 15 -H "@$T3CODE_READER" -H 'x-t3-orchestration-protocol: 2' "$1$2"
}

# Make sure the reader session works, minting one when the file is missing
# or the server refuses it (expired, or the state was reset). A server that
# does not answer is not a refusal: nothing is minted then.
ensure_reader() {
  local base="$1" code=000
  if [ -s "$T3CODE_READER" ]; then
    code="$(curl -s -m 5 -o /dev/null -w '%{http_code}' -H "@$T3CODE_READER" "$base/api/projects" || true)"
    [ "$code" = 200 ] && return 0
    [ "$code" = 401 ] || [ "$code" = 403 ] || return 1
  fi
  local token
  token="$(t3 auth session issue --scope orchestration:read --ttl 400d \
    --label daedalus-status --json 2>/dev/null | jq -er '.token')" || return 1
  (
    umask 077
    printf 'Authorization: Bearer %s\n' "$token" >"$T3CODE_READER.new"
    mv "$T3CODE_READER.new" "$T3CODE_READER"
  )
}
