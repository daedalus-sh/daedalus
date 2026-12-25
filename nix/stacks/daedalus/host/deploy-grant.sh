# Mint the deploy reader's GitHub grants and publish them, with the App's
# installation facts, where only the reader (`daedalus-deploy-reader`,
# agent/edge/src/deploy.rs) can read them.
# Inlined after host/github-lib.sh; expects PEM, CLIENT_ID, OWNER, OWNER_ID,
# TOKEN_DIR (the primary minter's directory, read for its installation facts
# and the trusted accounts), OUT_DIR (root-owned, root-only-writable, the
# reader's binding) and READER_UID (the reader's host uid, the file's owner).
#
# ── why grants of their own ───────────────────────────────────────────────
#
# The deploy platform's pages read GitHub as the App: the App's status and
# rate limit, the installation's repositories, each repository's Pages site,
# its Pages builds and deployments, a commit, a file. The primary token
# (host/github-token.sh) writes checks and deployments; it never leaves its
# directory for the reader. These are cut to the reads:
#
#   read-only     `metadata`, `contents`, `pages` and `deployments`, each
#                 `read`, narrowed to what the installation was granted. A
#                 token whose answer names any other permission, or any value
#                 but `read`, is revoked unpublished.
#   one per       one token per account the box trusts (the owner's
#   installation  installation and each other installation the primary minter
#                 holds a token for), over the repositories that installation
#                 reaches and no other: Pages are found by listing them.
#   short-lived   GitHub's hour, refreshed every 20 minutes by the timer, the
#                 previous tokens revoked once the new ones are published.
#
# ── the published file ────────────────────────────────────────────────────
#
# $OUT_DIR/github.json, 0400, owned by READER_UID, replaced by a rename:
#
#   { version: 2, generation, mintedAt,
#     owner: { mtimeMs, document } | null, the owner's installation file,
#     others: { mtimeMs, document } | null, the others' file, each token
#             replaced by `hasToken` (below),
#     grants: [{ account, accountId, installation, owner, permissions,
#                token, expiresAt }],
#     refused: [{ account, reason }],
#     lastError? }
#
# `expiresAt` is epoch seconds. The facts carry no token: the controller
# reads them through the reader to answer the App's status as Node does.
#
# ── failure policy ────────────────────────────────────────────────────────
#
# One account failing keeps that account's previous grant while it has ten
# minutes left, and records why. Nothing at all to publish: the previous file
# is kept on the same terms, otherwise removed. Exit 0 in all of these (the
# next tick retries); only a key that will not sign exits 1, so monitoredJobs
# mails it. GitHub hears from this unit at most once a minute.

set -euo pipefail

OUT="$OUT_DIR/github.json"
WANTED='{"permissions":{"metadata":"read","contents":"read","pages":"read","deployments":"read"}}'
ALLOWED='["metadata","contents","pages","deployments"]'
MIN_INTERVAL=60
KEEP_REMAINING=600

NOW="$(date +%s)"
NOW_ISO="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
GENERATION="$(date +%s%N)"
FLOOR="$((NOW + KEEP_REMAINING))"

gh_init

have_prev() {
  [ -f "$OUT" ] && [ ! -L "$OUT" ] && jq -e 'type == "object" and .version == 2 and (.grants | type) == "array"' "$OUT" >/dev/null 2>&1
}

prev_attempt_epoch() {
  local minted failed
  minted="$(jq -r '(.mintedAt // "") | try fromdateiso8601 catch 0' "$OUT" 2>/dev/null || echo 0)"
  failed="$(jq -r '(.lastError.at // "") | try fromdateiso8601 catch 0' "$OUT" 2>/dev/null || echo 0)"
  if [ "${failed:-0}" -gt "${minted:-0}" ]; then echo "$failed"; else echo "${minted:-0}"; fi
}

prev_valid() {
  have_prev || return 1
  jq -e --argjson floor "$FLOOR" 'any(.grants[]; .expiresAt > $floor)' "$OUT" >/dev/null 2>&1
}

# stdin (a JSON object) → $OUT, 0400, the reader's, by rename.
publish() {
  local tmp="$OUT_DIR/.github.json.new"
  rm -f -- "$tmp"
  cat >"$tmp"
  chmod 0400 "$tmp"
  chown "$READER_UID" "$tmp"
  mv -f -- "$tmp" "$OUT"
}

# Revoke every token in file $1's `.grants` that file $2's does not carry.
# Each token goes to gh_revoke in a file of its own; jq compares the files'
# tokens, never an argument. Best-effort: they die within the hour anyway.
revoke_dropped() {
  local from="$1" keep="$2" n i
  [ -s "$from" ] || return 0
  if [ -s "$keep" ]; then
    jq -c --slurpfile k "$keep" '[.grants[]? | select(.token as $t | ($k[0].grants // []) | all(.token != $t)) | {token}]' \
      "$from" >"$GH_TMP/drop.json" 2>/dev/null || return 0
  else
    jq -c '[.grants[]? | {token}]' "$from" >"$GH_TMP/drop.json" 2>/dev/null || return 0
  fi
  n="$(jq length "$GH_TMP/drop.json")"
  for ((i = 0; i < n; i++)); do
    jq -c ".[$i]" "$GH_TMP/drop.json" >"$GH_TMP/drop-one.json"
    gh_revoke "$GH_TMP/drop-one.json" || echo "could not revoke a previous deploy grant; it expires on its own" >&2
  done
}

failure() {
  echo "deploy grant: $1" >&2
  if prev_valid; then
    jq --arg at "$NOW_ISO" --arg reason "$1" '. + {lastError: {at: $at, reason: $reason}}' "$OUT" >"$GH_TMP/kept.json"
    publish <"$GH_TMP/kept.json"
  elif have_prev; then
    cp -- "$OUT" "$GH_TMP/prev.json"
    rm -f -- "$OUT"
    revoke_dropped "$GH_TMP/prev.json" ""
  fi
  exit 0
}

# ── the installation facts, without their tokens ──────────────────────────
#
# Each of the primary minter's files as a document with every token replaced
# by `hasToken`, and its mtime in ms (Node's `stale` is the file's age), or
# null when it is not there or not JSON. Republished on every run, throttled
# or not, so the facts follow the primary minter (a path unit runs this when
# either file changes).

facts_of() {
  local f="$1"
  if [ -f "$f" ] && [ ! -L "$f" ]; then
    jq -c --argjson m "$(stat -c %.3Y "$f")" '{mtimeMs: ($m * 1000), document: walk(
        if type == "object" and has("token")
        then del(.token) + {hasToken: ((.token // "") | type == "string" and length > 0)}
        else . end)}' "$f" 2>/dev/null || echo null
  else
    echo null
  fi
}
facts_of "$TOKEN_DIR/installation.json" >"$GH_TMP/owner.json"
facts_of "$TOKEN_DIR/installations.json" >"$GH_TMP/others.json"

# ── throttle ──────────────────────────────────────────────────────────────

if have_prev && [ $((NOW - $(prev_attempt_epoch))) -lt "$MIN_INTERVAL" ]; then
  echo "GitHub was last asked less than ${MIN_INTERVAL}s ago; not asking again yet, the facts republished" >&2
  jq --slurpfile o "$GH_TMP/owner.json" --slurpfile x "$GH_TMP/others.json" '. + {owner: $o[0], others: $x[0]}' \
    "$OUT" >"$GH_TMP/kept.json"
  publish <"$GH_TMP/kept.json"
  exit 0
fi

if [ ! -r "$PEM" ] || ! gh_app_auth; then
  echo "could not sign a JWT with the App's private key ($PEM)" >&2
  prev_valid || { have_prev && cp -- "$OUT" "$GH_TMP/prev.json" && rm -f -- "$OUT" && revoke_dropped "$GH_TMP/prev.json" ""; } || true
  exit 1
fi

# The accounts: the owner, and every other installation the primary minter
# holds a token for (it mints only for accounts the box trusts).
jq -c --arg login "$OWNER" --argjson id "$OWNER_ID" '
  [{login: $login, id: $id}] + [(.document.installations? // [])[]?
    | select(.state == "ok" and (.account.login | type) == "string" and (.account.id | type) == "number")
    | {login: .account.login, id: .account.id}]
  | unique_by(.id)' "$GH_TMP/others.json" >"$GH_TMP/accounts.json" 2>/dev/null ||
  jq -nc --arg login "$OWNER" --argjson id "$OWNER_ID" '[{login: $login, id: $id}]' >"$GH_TMP/accounts.json"

if have_prev; then cp -- "$OUT" "$GH_TMP/prev.json"; else : >"$GH_TMP/prev.json"; fi
echo '[]' >"$GH_TMP/grants.json"
echo '[]' >"$GH_TMP/refused.json"

add_grant() {
  jq -c --slurpfile g "$1" '. + [$g[0]]' "$GH_TMP/grants.json" >"$GH_TMP/grants.next"
  mv -f -- "$GH_TMP/grants.next" "$GH_TMP/grants.json"
}
add_refused() {
  jq -c --arg account "$1" --arg reason "$2" '. + [{account: $account, reason: $reason}]' \
    "$GH_TMP/refused.json" >"$GH_TMP/refused.next"
  mv -f -- "$GH_TMP/refused.next" "$GH_TMP/refused.json"
}
account_failed() {
  local login="$1" reason="$2" id="$3"
  echo "deploy grant for $login: $reason" >&2
  add_refused "$login" "$reason"
  if [ -s "$GH_TMP/prev.json" ] && jq -e --arg a "$login" --argjson id "$id" --argjson floor "$FLOOR" \
    'first(.grants[]? | select(.accountId == $id and .expiresAt > $floor)) | .account = $a' \
    "$GH_TMP/prev.json" >"$GH_TMP/kept-grant.json" 2>/dev/null; then
    add_grant "$GH_TMP/kept-grant.json"
  fi
}

# ── one grant per installation ────────────────────────────────────────────

mint_for() {
  local login="$1" id="$2" rc owner=false
  [ "$id" = "$OWNER_ID" ] && owner=true

  rc=0
  gh_installation "$id" "$login" || rc=$?
  case "$rc" in
  0) ;;
  2)
    account_failed "$login" "$GH_REASON" "$id"
    return 0
    ;;
  *)
    account_failed "$login" "$GH_ERROR" "$id"
    return 0
    ;;
  esac
  # What GitHub calls it now: the name may have moved since the hourly token.
  login="$GH_LOGIN"

  printf '%s' "$WANTED" >"$GH_TMP/wanted.json"
  if ! gh_narrow "$GH_TMP/wanted.json" "$GH_TMP/installation.json" "$GH_TMP/request.json" "$GH_TMP/missing.json"; then
    account_failed "$login" "could not narrow the permissions to the installation's grant" "$id"
    return 0
  fi
  if ! jq -e '.permissions.metadata == "read"' "$GH_TMP/request.json" >/dev/null 2>&1; then
    add_refused "$login" "the App's installation has not granted metadata: read"
    return 0
  fi
  if ! gh_mint "$GH_TMP/request.json"; then
    account_failed "$login" "$GH_ERROR" "$id"
    return 0
  fi

  # GitHub's answer must be exactly the grant asked for, over the
  # repositories the installation reaches.
  if ! jq -e --slurpfile q "$GH_TMP/request.json" --slurpfile i "$GH_TMP/installation.json" \
    --argjson allowed "$ALLOWED" --argjson floor "$FLOOR" '
      (.permissions | type) == "object" and .permissions == $q[0].permissions
      and all(.permissions | to_entries[]; .value == "read" and (.key as $k | $allowed | index($k) != null))
      and .repository_selection == $i[0].repository_selection
      and (.token | type == "string" and length <= 4096 and test("^[A-Za-z0-9._-]+\\z"))
      and ((.expires_at // "" | try fromdateiso8601 catch 0) > $floor)
    ' "$GH_TMP/token.json" >/dev/null 2>&1; then
    gh_revoke "$GH_TMP/token.json" || echo "could not revoke the refused token; it expires on its own" >&2
    account_failed "$login" "GitHub minted a grant broader than metadata, contents, pages and deployments, read" "$id"
    return 0
  fi

  jq -c --slurpfile i "$GH_TMP/installation.json" --arg login "$login" --argjson id "$id" --argjson owner "$owner" '{
      account: $login, accountId: $id, installation: $i[0].id, owner: $owner,
      permissions, token, expiresAt: (.expires_at | fromdateiso8601)
    }' "$GH_TMP/token.json" >"$GH_TMP/grant.json"
  add_grant "$GH_TMP/grant.json"
}

n="$(jq length "$GH_TMP/accounts.json")"
for ((a = 0; a < n; a++)); do
  login="$(jq -r ".[$a].login" "$GH_TMP/accounts.json")"
  id="$(jq -r ".[$a].id" "$GH_TMP/accounts.json")"
  [[ "$id" =~ ^[0-9]+$ ]] || continue
  mint_for "$login" "$id"
done

# ── publish, then retire the previous tokens ──────────────────────────────

jq -n --slurpfile o "$GH_TMP/owner.json" --slurpfile x "$GH_TMP/others.json" --slurpfile g "$GH_TMP/grants.json" \
  --slurpfile r "$GH_TMP/refused.json" --arg at "$NOW_ISO" --argjson gen "$GENERATION" '{
    version: 2, generation: $gen, mintedAt: $at,
    owner: $o[0], others: $x[0], grants: $g[0], refused: $r[0]
  }' >"$GH_TMP/github.json"
publish <"$GH_TMP/github.json"
cp -- "$OUT" "$GH_TMP/now.json"
revoke_dropped "$GH_TMP/prev.json" "$GH_TMP/now.json"
echo "published $(jq '.grants | length' "$GH_TMP/now.json") deploy grant(s); refused: $(jq -c '[.refused[].account]' "$GH_TMP/now.json")" >&2
