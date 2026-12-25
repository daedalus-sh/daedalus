# Mint the feed reader's GitHub Actions grants and publish them, with the
# repositories the Actions tabs watch, where only the reader
# (`daedalus-feeds`, agent/edge/src/feed/live/actions.rs) can read them.
# Inlined after host/github-lib.sh; expects PEM, CLIENT_ID, OWNER, OWNER_ID,
# TOKEN_DIR (the primary minter's directory, read for the trusted accounts),
# APPS (the registry's app names, a JSON array), VERCEL_TOKEN_FILE (or ""),
# OUT_DIR (root-owned, root-only-writable, shared with host/feeds-grant.sh)
# and READER_UID (the reader's host uid, the published file's owner).
#
# ── why grants of their own ───────────────────────────────────────────────
#
# The Actions tabs read every watched repository's runs, workflows and jobs,
# private ones included. The primary token (host/github-token.sh) writes
# checks and deployments and reads contents; it is never mounted into the
# reader. These are cut to what the tabs read and nothing else:
#
#   read-only     `actions: read` and `metadata: read`, no `contents`: no
#                 file of any repository is readable with them. A token
#                 whose answer names any other permission, or any value but
#                 `read`, is revoked unpublished.
#   watched       one token per account (the owner's installation and each
#   repositories  installation the primary minter holds a token for, which
#   only          is every account the box trusts), bound by id to that
#                 account's watched repositories alone. GitHub's answer and
#                 the token's own `/installation/repositories` are both
#                 checked before it is published.
#   short-lived   GitHub's hour, refreshed every 20 minutes by the timer, the
#                 previous tokens revoked once the new ones are published.
#
# The watched list is the app's `knownRepos`: every app the box builds, the
# engine when the box's operator owns it, and every off-box project naming a
# repository, which takes the primary token and the Vercel token to find
# (`daedalus-agent actions-watched`, agent/src/controller/actions_watched.rs).
# The reader holds neither, so the host names the repositories beside the
# grants. Names only, nothing secret.
#
# ── the published file ────────────────────────────────────────────────────
#
# $OUT_DIR/actions.json, 0400, owned by READER_UID, replaced by a rename:
#
#   { version: 1, generation, mintedAt,
#     watched: [{ fullName, kind }],
#     grants: [{ account, accountId, installation,
#                repositories: [{ id, fullName }], permissions, token,
#                expiresAt }],
#     refused: [{ account, reason }],
#     lastError? }
#
# `expiresAt` is epoch seconds. A watched repository no grant covers is
# answered `needs-actions` by the reader.
#
# $OUT_DIR/actions-files.json, on the same terms: the workflow files of every
# watched repository, as text, for the workflows tab. The grants carry no
# `contents`, so the reader cannot read them; the host reads them here with
# the primary minter's tokens (`daedalus-agent actions-files`), refetching
# only a file whose blob sha changed and not at all within ten minutes of
# the last read (Node's cache), and the reader scans the text. Read-only
# text of files GitHub serves to the App anyway; no token goes in it:
#
#   { version: 1, repos: [{ fullName, access, files: [{ path, sha, text }] }] }
#
# A failed read keeps the previous file.
#
# ── failure policy ────────────────────────────────────────────────────────
#
# The watched list or GitHub's installation list unreadable: the previous
# file is kept while its grants have ten minutes left, the failure recorded;
# otherwise it is removed, and the tabs keep the app's values. One account
# failing keeps that account's previous grant on the same terms and records
# why. Exit 0 in all of these (the next tick retries); only a key that will
# not sign exits 1, so monitoredJobs mails it. GitHub hears from this unit at
# most once a minute.

set -euo pipefail

OUT="$OUT_DIR/actions.json"
WANTED='{"permissions":{"actions":"read","metadata":"read"}}'
MIN_INTERVAL=60
KEEP_REMAINING=600
MAX_PAGES=10

NOW="$(date +%s)"
NOW_ISO="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
GENERATION="$(date +%s%N)"
FLOOR="$((NOW + KEEP_REMAINING))"

gh_init

have_prev() {
  [ -f "$OUT" ] && [ ! -L "$OUT" ] && jq -e 'type == "object" and (.grants | type) == "array"' "$OUT" >/dev/null 2>&1
}

prev_attempt_epoch() {
  local minted failed
  minted="$(jq -r '(.mintedAt // "") | try fromdateiso8601 catch 0' "$OUT" 2>/dev/null || echo 0)"
  failed="$(jq -r '(.lastError.at // "") | try fromdateiso8601 catch 0' "$OUT" 2>/dev/null || echo 0)"
  if [ "${failed:-0}" -gt "${minted:-0}" ]; then echo "$failed"; else echo "${minted:-0}"; fi
}

# Whether the previous file still holds a grant worth serving.
prev_valid() {
  have_prev || return 1
  jq -e --argjson floor "$FLOOR" 'any(.grants[]; .expiresAt > $floor)' "$OUT" >/dev/null 2>&1
}

# stdin (a JSON object) → $1 (default $OUT), 0400, the reader's, by rename.
publish() {
  local to="${1:-$OUT}"
  local tmp="$OUT_DIR/.${to##*/}.new"
  rm -f -- "$tmp"
  cat >"$tmp"
  chmod 0400 "$tmp"
  chown "$READER_UID" "$tmp"
  mv -f -- "$tmp" "$to"
}

# Revoke every token in JSON file $1's `.grants` that file $2's does not
# carry. Each token goes to gh_revoke in a file of its own; jq compares the
# two files' tokens, never an argument. Best-effort: they die within the
# hour anyway.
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
    gh_revoke "$GH_TMP/drop-one.json" || echo "could not revoke a previous Actions grant; it expires on its own" >&2
  done
}

# Nothing to publish this time: keep the previous file while it is worth
# serving, the failure recorded; otherwise take it away.
failure() {
  echo "actions grant: $1" >&2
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

# ── throttle ──────────────────────────────────────────────────────────────

if have_prev && [ $((NOW - $(prev_attempt_epoch))) -lt "$MIN_INTERVAL" ]; then
  echo "GitHub was last asked less than ${MIN_INTERVAL}s ago; not asking again yet" >&2
  exit 0
fi

if [ ! -r "$PEM" ] || ! gh_app_auth; then
  echo "could not sign a JWT with the App's private key ($PEM)" >&2
  prev_valid || { have_prev && cp -- "$OUT" "$GH_TMP/prev.json" && rm -f -- "$OUT" && revoke_dropped "$GH_TMP/prev.json" ""; } || true
  exit 1
fi

# ── what the tabs watch ───────────────────────────────────────────────────

# The owner by number: GitHub's current name replaces the last known one.
# When GitHub does not say, each account below says why.
gh_installation || true
watched_args=(--token-dir "$TOKEN_DIR" --owner "$OWNER" --apps "$APPS")
if [ -n "$VERCEL_TOKEN_FILE" ] && [ -r "$VERCEL_TOKEN_FILE" ]; then
  watched_args+=(--vercel-token "$VERCEL_TOKEN_FILE")
fi
if ! daedalus-agent actions-watched "${watched_args[@]}" >"$GH_TMP/watched.json" 2>"$GH_TMP/watched.err"; then
  failure "listing the watched repositories: $(gh_redact <"$GH_TMP/watched.err")"
fi
jq -e '.version == 1 and (.repos | type) == "array"
  and all(.repos[]; (.fullName | type) == "string" and (.fullName | test("^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$"))
                    and (.kind | IN("app", "engine", "project")))' "$GH_TMP/watched.json" >/dev/null 2>&1 ||
  failure "the watched list is not one this host will publish"

# The accounts: the owner, and every other installation the primary minter
# holds a token for (it mints only for accounts the box trusts).
jq -c --arg login "$OWNER" --argjson id "$OWNER_ID" '
  [{login: $login, id: $id}] + [(.installations // [])[]
    | select(.state == "ok" and (.account.login | type) == "string" and (.account.id | type) == "number")
    | {login: .account.login, id: .account.id}]
  | unique_by(.id)' "$TOKEN_DIR/installations.json" >"$GH_TMP/accounts.json" 2>/dev/null ||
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
# One account failed: keep its previous grant while it is worth serving.
account_failed() {
  local login="$1" reason="$2" id="$3"
  echo "actions grant for $login: $reason" >&2
  add_refused "$login" "$reason"
  if [ -s "$GH_TMP/prev.json" ] && jq -e --arg a "$login" --argjson id "$id" --argjson floor "$FLOOR" \
    'first(.grants[]? | select(.accountId == $id and .expiresAt > $floor)) | .account = $a' \
    "$GH_TMP/prev.json" >"$GH_TMP/kept-grant.json" 2>/dev/null; then
    add_grant "$GH_TMP/kept-grant.json"
  fi
}

# ── one grant per account ─────────────────────────────────────────────────

mint_for() {
  local login="$1" id="$2" rc page n
  jq -c --arg a "$login" '[.repos[] | select((.fullName | split("/")[0] | ascii_downcase) == ($a | ascii_downcase)) | .fullName | ascii_downcase]' \
    "$GH_TMP/watched.json" >"$GH_TMP/names.json"
  [ "$(jq length "$GH_TMP/names.json")" -gt 0 ] || return 0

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

  # The installation's repositories, through a metadata-only token revoked
  # as soon as the list is read.
  printf '%s' '{"permissions":{"metadata":"read"}}' >"$GH_TMP/probe-request.json"
  if ! gh_mint "$GH_TMP/probe-request.json"; then
    account_failed "$login" "$GH_ERROR" "$id"
    return 0
  fi
  mv -f -- "$GH_TMP/token.json" "$GH_TMP/probe.json"
  if ! jq -j .token "$GH_TMP/probe.json" | gh_write_config "$GH_TMP/probe.curlrc"; then
    gh_revoke "$GH_TMP/probe.json" || true
    account_failed "$login" "GitHub minted a token this host will not use" "$id"
    return 0
  fi
  echo '[]' >"$GH_TMP/listed.json"
  for ((page = 1; page <= MAX_PAGES; page++)); do
    if ! gh_api GET "/installation/repositories?per_page=100&page=$page" "$GH_TMP/probe.curlrc" || [ "$GH_STATUS" != 200 ]; then
      gh_revoke "$GH_TMP/probe.json" || echo "could not revoke the listing token; it expires on its own" >&2
      account_failed "$login" "listing the installation's repositories: ${GH_ERROR:-$(gh_message)}" "$id"
      return 0
    fi
    jq -c --slurpfile b "$GH_TMP/body" '. + [$b[0].repositories[]? | select((.id | type) == "number") | {id, fullName: .full_name}]' \
      "$GH_TMP/listed.json" >"$GH_TMP/listed.next"
    mv -f -- "$GH_TMP/listed.next" "$GH_TMP/listed.json"
    n="$(jq '.repositories | length' "$GH_TMP/body" 2>/dev/null || echo 0)"
    [ "$n" -ge 100 ] || break
  done
  gh_revoke "$GH_TMP/probe.json" || echo "could not revoke the listing token; it expires on its own" >&2

  jq -c --slurpfile w "$GH_TMP/names.json" '[.[] | select((.fullName | ascii_downcase) as $n | $w[0] | index($n) != null)] | unique_by(.id)' \
    "$GH_TMP/listed.json" >"$GH_TMP/repos.json"
  if [ "$(jq length "$GH_TMP/repos.json")" -eq 0 ]; then
    add_refused "$login" "the App's installation reaches none of this account's watched repositories"
    return 0
  fi

  printf '%s' "$WANTED" >"$GH_TMP/wanted.json"
  if ! gh_narrow "$GH_TMP/wanted.json" "$GH_TMP/installation.json" "$GH_TMP/narrowed.json" "$GH_TMP/missing.json"; then
    account_failed "$login" "could not narrow the permissions to the installation's grant" "$id"
    return 0
  fi
  if ! jq -e '.permissions.actions == "read"' "$GH_TMP/narrowed.json" >/dev/null 2>&1; then
    add_refused "$login" "the App's installation has not granted actions: read"
    return 0
  fi
  jq -c --slurpfile r "$GH_TMP/repos.json" '{repository_ids: [$r[0][].id], permissions}' \
    "$GH_TMP/narrowed.json" >"$GH_TMP/request.json"
  if ! gh_mint "$GH_TMP/request.json"; then
    account_failed "$login" "$GH_ERROR" "$id"
    return 0
  fi

  # GitHub's answer must be exactly the grant asked for.
  if ! jq -e --slurpfile q "$GH_TMP/request.json" --argjson floor "$FLOOR" '
      (.permissions | type) == "object" and .permissions == $q[0].permissions
      and .permissions.actions == "read"
      and all(.permissions | to_entries[]; .value == "read" and (.key | IN("actions", "metadata")))
      and .repository_selection == "selected"
      and (.repositories | type == "array")
      and ([.repositories[].id] | sort) == ($q[0].repository_ids | sort)
      and (.token | type == "string" and length <= 4096 and test("^[A-Za-z0-9._-]+\\z"))
      and ((.expires_at // "" | try fromdateiso8601 catch 0) > $floor)
    ' "$GH_TMP/token.json" >/dev/null 2>&1; then
    gh_revoke "$GH_TMP/token.json" || echo "could not revoke the refused token; it expires on its own" >&2
    account_failed "$login" "GitHub minted a grant broader than actions and metadata, read, on the watched repositories" "$id"
    return 0
  fi
  # And what the token itself reaches: those repositories, no other.
  if ! jq -j .token "$GH_TMP/token.json" | gh_write_config "$GH_TMP/grant.curlrc" ||
    ! gh_api GET '/installation/repositories?per_page=100' "$GH_TMP/grant.curlrc" ||
    [ "$GH_STATUS" != 200 ] ||
    ! jq -e --slurpfile q "$GH_TMP/request.json" '
      .total_count == ($q[0].repository_ids | length)
      and ([.repositories[]?.id] | sort) == ($q[0].repository_ids | sort)
    ' "$GH_TMP/body" >/dev/null 2>&1; then
    gh_revoke "$GH_TMP/token.json" || echo "could not revoke the refused token; it expires on its own" >&2
    account_failed "$login" "could not confirm the grant reaches the watched repositories alone" "$id"
    return 0
  fi

  jq -c --slurpfile r "$GH_TMP/repos.json" --slurpfile i "$GH_TMP/installation.json" \
    --arg login "$login" --argjson id "$id" '{
      account: $login, accountId: $id, installation: $i[0].id,
      repositories: $r[0], permissions, token,
      expiresAt: (.expires_at | fromdateiso8601)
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

jq -n --slurpfile w "$GH_TMP/watched.json" --slurpfile g "$GH_TMP/grants.json" \
  --slurpfile r "$GH_TMP/refused.json" --arg at "$NOW_ISO" --argjson gen "$GENERATION" '{
    version: 1, generation: $gen, mintedAt: $at,
    watched: $w[0].repos, grants: $g[0], refused: $r[0]
  }' >"$GH_TMP/actions.json"
publish <"$GH_TMP/actions.json"
cp -- "$OUT" "$GH_TMP/now.json"
revoke_dropped "$GH_TMP/prev.json" "$GH_TMP/now.json"
echo "published $(jq '.grants | length' "$GH_TMP/now.json") Actions grant(s) on $(jq '[.grants[].repositories[]] | length' "$GH_TMP/now.json") of $(jq '.watched | length' "$GH_TMP/now.json") watched repositories; refused: $(jq -c '[.refused[].account]' "$GH_TMP/now.json")" >&2

# ── the workflow files ────────────────────────────────────────────────────

FILES_OUT="$OUT_DIR/actions-files.json"
files_args=(--token-dir "$TOKEN_DIR" --owner "$OWNER" --watched "$GH_TMP/watched.json" --fresh-for 600)
if [ -f "$FILES_OUT" ] && [ ! -L "$FILES_OUT" ]; then
  files_args+=(--previous "$FILES_OUT")
fi
if daedalus-agent actions-files "${files_args[@]}" >"$GH_TMP/files.json" 2>"$GH_TMP/files.err" &&
  jq -e '.version == 1 and (.repos | type) == "array"
    and all(.repos[]; (.fullName | type) == "string" and (.files | type) == "array")' \
    "$GH_TMP/files.json" >/dev/null 2>&1; then
  publish "$FILES_OUT" <"$GH_TMP/files.json"
  echo "published the workflow files of $(jq '.repos | length' "$GH_TMP/files.json") repositories" >&2
else
  echo "actions grant: reading the workflow files: $(gh_redact <"$GH_TMP/files.err"); the previous files are kept" >&2
fi
