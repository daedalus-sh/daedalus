# Project the GitHub App's installation tokens for the run reader
# (`daedalus-runners`, agent/edge/src/runners.rs).
#
# This is a SECOND COPY of the installation tokens, on purpose. The
# github-token verb (host/github-token.sh) mints them into TOKEN_DIR as the
# operator's files, 0400; the reader runs as an adapter uid of its own, never
# the operator, so it cannot read them there. Rather than run the reader as
# the operator, this copies what it uses, and nothing else, into OUT_DIR (a
# tmpfs directory under /run): each installation's state, its account's number and
# name, and the token, in the verb's two file names, 0400, owned by READER_UID alone. The
# tokens expire within the hour and carry only what the App grants; nothing
# is minted here and the App's key is never read.
#
# Run by daedalus-runners-tokens.path each time the verb publishes, and
# before the reader starts: each run rewrites the copy from the verb's
# current files, and removes a copy whose source is gone (the reader then
# answers that the account has no token). Expects TOKEN_DIR, OUT_DIR and
# READER_UID.

set -euo pipefail

# $1: the file's name in both directories, $2: the jq filter.
project() {
  local src="$TOKEN_DIR/$1" tmp
  if ! { [ -f "$src" ] && [ ! -L "$src" ] && jq -e 'type == "object"' "$src" >/dev/null 2>&1; }; then
    rm -f "$OUT_DIR/$1"
    return
  fi
  tmp="$(mktemp "$OUT_DIR/.$1.XXXXXX")"
  jq -c "$2" "$src" >"$tmp"
  chmod 0400 "$tmp"
  chown "$READER_UID:$READER_UID" "$tmp"
  mv -f "$tmp" "$OUT_DIR/$1"
}

entry='{state: (.state // null), account: {login: (.account.login // null), id: (.account.id // null)}, token: (.token // null)}'
project installation.json "$entry"
project installations.json "{installations: [(.installations // [])[] | $entry]}"
