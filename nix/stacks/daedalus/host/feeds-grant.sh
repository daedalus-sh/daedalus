# Mint the feed reader's GitHub grant and publish it where only the reader
# (`daedalus-feeds`, agent/edge/src/feed/live/grant.rs) can read it.
# Inlined after host/github-lib.sh; expects PEM, CLIENT_ID, OWNER, OWNER_ID,
# OUT_DIR (root-owned, root-only-writable) and READER_UID (the reader's host
# uid, the published file's owner).
#
# ── why a grant of its own ────────────────────────────────────────────────
#
# Everything the reader asks GitHub is public: release lists, tags and
# comparisons of public repositories. Anonymous, those share this address's
# 60 requests an hour with everything else on the box, and a spent budget
# leaves Updates rows without notes. An installation token lifts that limit,
# and that is ALL the reader needs from it — so this token is cut to buy
# nothing else. The primary token (host/github-token.sh) writes checks and
# deployments and reads every repository of the installation, private ones
# included; it is never mounted into the reader. This one is:
#
#   read-only     `metadata` and `contents`, `read` each, narrowed to what the
#                 installation was granted. A token whose answer names any
#                 other permission, or any value but `read`, is revoked
#                 unpublished.
#   one public    bound by id to ONE public repository of the installation
#   repository    (the lowest id), so even `contents: read` reaches nothing
#                 an anonymous reader could not. GitHub's answer and the
#                 token's own `/installation/repositories` are both checked
#                 before it is published; an installation with no public
#                 repository gets no grant.
#   short-lived   GitHub's hour, refreshed every 20 minutes by the timer, the
#                 previous token revoked once the new one is published.
#
# The key stays here for the reason host/github-token.sh gives: the reader
# talks to the internet, and the key mints for every repository.
#
# ── the published file ────────────────────────────────────────────────────
#
# $OUT_DIR/feeds.json, 0400, owned by READER_UID, replaced by a rename so a
# reader sees the old file or the new one, never half of either:
#
#   { version: 1, state: "ok", reason: null, generation, installation,
#     repository: { id, private: false }, permissions, token, expiresAt,
#     mintedAt }
#   { version: 1, state: "refused" | "error" | "not-installed", reason,
#     generation, mintedAt }
#
# `expiresAt` is epoch seconds; `generation` is new on every publish. The
# reader treats anything but a valid `ok` as no grant: it reads anonymously
# and says why on the row.
#
# ── failure policy ────────────────────────────────────────────────────────
#
# GitHub down or refusing: a published token with more than ten minutes left
# is kept and the failure recorded as `lastError`; otherwise `error`, no
# token. Not installed or suspended: the previous token is revoked and the
# state says so. A grant broader than asked: revoked, `refused`. Exit 0 in
# all of these (the next tick retries; the reader falls back on its own);
# only a key that will not sign exits 1, so monitoredJobs mails it. Like the
# primary minter, GitHub hears from this unit at most once a minute.

set -euo pipefail

OUT="$OUT_DIR/feeds.json"
WANTED='{"permissions":{"metadata":"read","contents":"read"}}'
# The names a published grant may carry, each `read`. The reader enforces
# the same set (grant.rs `ALLOWED`); `actions` is there for the Actions
# pages, which ask for it only once they read through this reader.
ALLOWED='["actions","contents","metadata"]'
MIN_INTERVAL=60
KEEP_REMAINING=600

NOW="$(date +%s)"
NOW_ISO="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
GENERATION="$(date +%s%N)"

gh_init

have_prev() {
  [ -f "$OUT" ] && [ ! -L "$OUT" ] && jq -e 'type == "object"' "$OUT" >/dev/null 2>&1
}

prev_number() {
  jq -r "($1) // 0 | numbers" "$OUT" 2>/dev/null || echo 0
}

prev_attempt_epoch() {
  local minted failed
  minted="$(jq -r '(.mintedAt // "") | try fromdateiso8601 catch 0' "$OUT" 2>/dev/null || echo 0)"
  failed="$(jq -r '(.lastError.at // "") | try fromdateiso8601 catch 0' "$OUT" 2>/dev/null || echo 0)"
  if [ "${failed:-0}" -gt "${minted:-0}" ]; then echo "$failed"; else echo "${minted:-0}"; fi
}

prev_token_valid() {
  have_prev || return 1
  jq -e '.state == "ok" and (.token | type) == "string" and .token != ""' "$OUT" >/dev/null 2>&1 || return 1
  [ "$(prev_number .expiresAt)" -gt "$((NOW + KEEP_REMAINING))" ]
}

# stdin (a JSON object) → $OUT, 0400, the reader's, by rename.
publish() {
  local tmp="$OUT_DIR/.feeds.json.new"
  rm -f -- "$tmp"
  cat >"$tmp"
  chmod 0400 "$tmp"
  chown "$READER_UID" "$tmp"
  mv -f -- "$tmp" "$OUT"
}

publish_state() {
  jq -n --arg state "$1" --arg reason "$2" --arg at "$NOW_ISO" --argjson g "$GENERATION" \
    '{version: 1, state: $state, reason: $reason, generation: $g, mintedAt: $at}' | publish
}

# The previous token stays, the failure recorded. jq reads the file, never an
# argument, so the token stays out of argv.
publish_kept() {
  jq --arg at "$NOW_ISO" --arg reason "$1" '. + {lastError: {at: $at, reason: $reason}}' "$OUT" >"$GH_TMP/kept.json"
  publish <"$GH_TMP/kept.json"
}

# Revoke the token in the published file, if it holds one. Best-effort: it
# dies within the hour anyway.
revoke_prev() {
  have_prev || return 0
  jq -e '(.token | type) == "string" and .token != ""' "$OUT" >/dev/null 2>&1 || return 0
  cp -- "$OUT" "$GH_TMP/prev.json"
  gh_revoke "$GH_TMP/prev.json" || echo "could not revoke the previous feed grant; it expires on its own" >&2
}

failure() {
  echo "feed grant: $1" >&2
  if prev_token_valid; then
    publish_kept "$1"
  else
    revoke_prev
    publish_state error "$1"
  fi
  exit 0
}

# A minted token that is not the grant asked for: revoke it, publish why.
refuse_token() {
  echo "feed grant refused: $1" >&2
  gh_revoke "$GH_TMP/token.json" || echo "could not revoke the refused token; it expires on its own" >&2
  revoke_prev
  publish_state refused "$1"
  exit 0
}

# ── throttle ──────────────────────────────────────────────────────────────

if have_prev && [ $((NOW - $(prev_attempt_epoch))) -lt "$MIN_INTERVAL" ]; then
  echo "GitHub was last asked less than ${MIN_INTERVAL}s ago; not asking again yet" >&2
  exit 0
fi

# ── the installation ──────────────────────────────────────────────────────

if [ ! -r "$PEM" ] || ! gh_app_auth; then
  echo "could not sign a JWT with the App's private key ($PEM)" >&2
  if ! prev_token_valid; then
    revoke_prev
    publish_state error "the host could not sign with the GitHub App's key"
  fi
  exit 1
fi

rc=0
gh_installation || rc=$?
case "$rc" in
0) ;;
2)
  revoke_prev
  publish_state not-installed "$GH_REASON"
  exit 0
  ;;
*) failure "$GH_ERROR" ;;
esac

# ── one public repository to bind it to ───────────────────────────────────
#
# Listing an installation's repositories takes an installation token: a
# metadata-only one, revoked as soon as the list is read.

printf '%s' '{"permissions":{"metadata":"read"}}' >"$GH_TMP/probe-request.json"
gh_mint "$GH_TMP/probe-request.json" || failure "$GH_ERROR"
mv -f -- "$GH_TMP/token.json" "$GH_TMP/probe.json"
if ! jq -j .token "$GH_TMP/probe.json" | gh_write_config "$GH_TMP/probe.curlrc"; then
  gh_revoke "$GH_TMP/probe.json" || true
  failure "GitHub minted a token this host will not use"
fi
listed=0
gh_api GET '/installation/repositories?per_page=100' "$GH_TMP/probe.curlrc" && [ "$GH_STATUS" = 200 ] && listed=1
cp -- "$GH_TMP/body" "$GH_TMP/repositories.json"
gh_revoke "$GH_TMP/probe.json" || echo "could not revoke the listing token; it expires on its own" >&2
[ "$listed" = 1 ] || failure "listing the installation's repositories: ${GH_ERROR:-$(gh_message)}"
if ! jq -e --argjson owner "$OWNER_ID" '
    [.repositories[]? | select(.private == false and .owner.id == $owner and (.id | type) == "number")]
    | min_by(.id) // empty | {id}
  ' "$GH_TMP/repositories.json" >"$GH_TMP/repository.json" 2>/dev/null; then
  revoke_prev
  publish_state refused "the App's installation holds no public repository to bind a read-only grant to"
  exit 0
fi

# ── the grant ─────────────────────────────────────────────────────────────

printf '%s' "$WANTED" >"$GH_TMP/wanted.json"
gh_narrow "$GH_TMP/wanted.json" "$GH_TMP/installation.json" "$GH_TMP/narrowed.json" "$GH_TMP/missing.json" ||
  failure "could not narrow the permissions to the installation's grant"
jq -c --slurpfile r "$GH_TMP/repository.json" '{repository_ids: [$r[0].id], permissions}' \
  "$GH_TMP/narrowed.json" >"$GH_TMP/request.json"
gh_mint "$GH_TMP/request.json" || failure "$GH_ERROR"

# GitHub's answer must be exactly the grant asked for: the permissions named,
# each `read` and in the allowed set, one public repository, the one asked.
jq -e --slurpfile q "$GH_TMP/request.json" --argjson allowed "$ALLOWED" --argjson floor "$((NOW + KEEP_REMAINING))" '
  (.permissions | type) == "object" and (.permissions | length) > 0
  and .permissions == $q[0].permissions
  and all(.permissions | to_entries[]; .value == "read" and (.key as $k | $allowed | index($k)) != null)
  and .repository_selection == "selected"
  and (.repositories | type == "array" and length == 1)
  and .repositories[0].id == $q[0].repository_ids[0] and .repositories[0].private == false
  and (.token | type == "string" and length <= 4096 and test("^[A-Za-z0-9._-]+\\z"))
  and ((.expires_at // "" | try fromdateiso8601 catch 0) > $floor)
' "$GH_TMP/token.json" >/dev/null 2>&1 ||
  refuse_token "GitHub minted a grant broader than read-only on one public repository"

# And what the token itself can reach: one repository, public, the owner's.
jq -j .token "$GH_TMP/token.json" | gh_write_config "$GH_TMP/grant.curlrc" ||
  refuse_token "GitHub minted a token this host will not use"
gh_api GET '/installation/repositories?per_page=2' "$GH_TMP/grant.curlrc" ||
  refuse_token "could not confirm the grant's reach: $GH_ERROR"
[ "$GH_STATUS" = 200 ] || refuse_token "could not confirm the grant's reach: $(gh_message)"
jq -e --slurpfile q "$GH_TMP/request.json" --argjson owner "$OWNER_ID" '
  .total_count == 1 and (.repositories | type == "array" and length == 1)
  and .repositories[0].id == $q[0].repository_ids[0]
  and .repositories[0].private == false and .repositories[0].owner.id == $owner
' "$GH_TMP/body" >/dev/null 2>&1 ||
  refuse_token "the grant reaches more than one public repository"

# ── publish, then retire the previous token ───────────────────────────────

if have_prev; then cp -- "$OUT" "$GH_TMP/prev.json"; else : >"$GH_TMP/prev.json"; fi
jq -n --slurpfile t "$GH_TMP/token.json" --slurpfile q "$GH_TMP/request.json" \
  --slurpfile i "$GH_TMP/installation.json" --arg at "$NOW_ISO" --argjson g "$GENERATION" '
  $t[0] as $t | {
    version: 1, state: "ok", reason: null, generation: $g,
    installation: $i[0].id,
    repository: {id: $q[0].repository_ids[0], private: false},
    permissions: $t.permissions,
    token: $t.token,
    expiresAt: ($t.expires_at | fromdateiso8601),
    mintedAt: $at
  }' | publish
if [ -s "$GH_TMP/prev.json" ] && jq -e '(.token | type) == "string" and .token != ""' "$GH_TMP/prev.json" >/dev/null 2>&1; then
  gh_revoke "$GH_TMP/prev.json" || echo "could not revoke the previous feed grant; it expires on its own" >&2
fi
echo "published a feed grant ($(jq -c .permissions "$GH_TMP/token.json")) on one public repository, expiring $(jq -r .expires_at "$GH_TMP/token.json")" >&2
