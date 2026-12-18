# Project the GitHub App's installation tokens for the run reader
# (`daedalus-runners`, agent/edge/src/runners.rs). The github-token verb
# (host/github-token.sh) mints them into TOKEN_DIR as the operator's, 0400;
# the reader runs as a uid of its own, so this writes, into OUT_DIR, the
# same two file names with only what the reader uses: each installation's
# state, account login and token. Nothing is minted here and nothing else of
# the verb's files leaves it. Expects TOKEN_DIR, OUT_DIR and READER_UID.
# Run by daedalus-runners-tokens.path each time the verb publishes, and
# before the reader starts. A missing source publishes an empty one: the
# reader then answers that the account has no token.

set -euo pipefail

# $1: the source file, $2: the jq filter, $3: the output's name.
project() {
  local src="$TOKEN_DIR/$1" tmp
  tmp="$(mktemp "$OUT_DIR/.$1.XXXXXX")"
  if [ -f "$src" ] && [ ! -L "$src" ] && jq -e 'type == "object"' "$src" >/dev/null 2>&1; then
    jq -c "$2" "$src" >"$tmp"
  else
    jq -cn "{} | $2" >"$tmp"
  fi
  chmod 0400 "$tmp"
  chown "$READER_UID:$READER_UID" "$tmp"
  mv -f "$tmp" "$OUT_DIR/$1"
}

entry='{state: (.state // null), account: {login: (.account.login // null)}, token: (.token // null)}'
project installation.json "$entry"
project installations.json "{installations: [(.installations // [])[] | $entry]}"
