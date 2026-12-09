# Register one just-in-time GitHub Actions runner, or remove one, on
# daedalus's behalf: the root helper's `runner-github` (daedalus-runners.nix),
# started as `daedalus-runner-github@<run id>` with the request as its
# `request` credential (host/lib.sh take_request).
#
# ── why the host does this ────────────────────────────────────────────────
#
# Registering a runner on a repository takes `administration: write` there:
# the permission that also changes the repository's settings and deletes it.
# The GitHub App holds it on every repository it is installed on, and its key
# is read on the host alone (host/github-token.sh). The token every other
# reader uses is minted without it; the one minted here is narrowed to
# `administration: write` on the ONE repository asked for, used for one call
# and revoked before the script ends. It is never published.
#
# A runner is registered for one workflow run, and only for a run that someone
# with write access started (a push, a manual or scheduled run, a release)
# from the repository's own code. A pull request's run is refused: on a
# public repository anyone may open one, and its job would run as the
# operator on the operator's machine. The app asks the same before it calls
# (lib/runners.ts judgeRun); this is the check it cannot skip.
#
# What crosses to the container is what GitHub answers a registration with:
# the just-in-time config, a credential for one runner that takes one job
# and is then gone from GitHub. The app hands it to the machine that will run
# it (the controller's `nodes.runner_start`) and keeps no copy.
#
# ── the request ───────────────────────────────────────────────────────────
#
# The payload, a JSON object:
#
#   {"op":"jit","repo":"<name>","run":<run id>,"name":"<runner>","labels":["self-hosted",…]}
#   {"op":"remove","repo":"<name>","runner":<id>}
#
# `repo` is `<account>/<name>`. The account is the App's owner or one the
# operator trusts (site.json `github.trustedAccounts`, here as
# $TRUSTED_ACCOUNTS, `<login>:<id>` each): any other is refused, and the
# installation is found by the id this box holds for that name, never by
# anything the request says. Every value is held to its shape here, so none
# can become a path, an option or JSON of its own.
#
# `jit` publishes $OUT_DIR/<run id>.json (0400, the operator's; the directory
# is root's alone to write, tmpfiles): {version, name, repo, runnerId,
# jitconfig, at}. Files older than two minutes are removed at every run: the
# app reads its answer within seconds, and a config nobody fetched is a
# credential lying about.
#
# Every refusal (a malformed request, the App not installed on the
# repository, GitHub saying no) is `refuse`, exit 0: the page that asked
# shows it. Only the key being unable to sign, or a publish failing, exits 1.

set -euo pipefail

RUN="$(run_id)" || exit 1
PAYLOAD="$(run_payload)" || exit 1

OP="$(jq -r '.op // "" | strings' <<<"$PAYLOAD")"
FULL="$(jq -r '.repo // "" | strings' <<<"$PAYLOAD")"

case "$RUN" in
*[!A-Za-z0-9_-]* | "") refuse "refusing run id '$RUN'" ;;
esac
case "$FULL" in
*/*/* | */ | /*) refuse "refusing repository '$FULL'" ;;
*/*) ;;
*) refuse "refusing repository '$FULL': it names no account" ;;
esac
ACCOUNT="${FULL%%/*}"
REPO="${FULL#*/}"
case "$ACCOUNT" in
*[!A-Za-z0-9-]* | "" | -*) refuse "refusing account name '$ACCOUNT'" ;;
esac
[ "${#ACCOUNT}" -le 39 ] || refuse "refusing an account name of ${#ACCOUNT} characters"
# A repository name: GitHub's alphabet, never starting with `.` or `-`.
case "$REPO" in
*[!A-Za-z0-9._-]* | "" | -* | .*) refuse "refusing repository name '$REPO'" ;;
esac
[ "${#REPO}" -le 100 ] || refuse "refusing a repository name of ${#REPO} characters"

# Whose installation: the owner's, or a trusted account's. GitHub's names
# do not tell case apart.
ACCOUNT_ID=""
if [ "${ACCOUNT,,}" = "${OWNER,,}" ]; then
  ACCOUNT_ID="$OWNER_ID"
  ACCOUNT="$OWNER"
else
  for t in "${TRUSTED_ACCOUNTS[@]}"; do
    login="${t%%:*}"
    if [ "${login,,}" = "${ACCOUNT,,}" ]; then
      ACCOUNT_ID="${t##*:}"
      ACCOUNT="$login"
      break
    fi
  done
fi
[[ "$ACCOUNT_ID" =~ ^[0-9]+$ ]] || refuse "$ACCOUNT is not the App's owner nor an account this box trusts"

gh_init

# Configs nobody fetched. Root's directory, so by name.
find "$OUT_DIR" -maxdepth 1 -type f -name '*.json' -mmin +2 -delete 2>/dev/null || true

# A token for this one repository, with the one permission. 0 minted (in
# $GH_TMP/token.json); otherwise the run is refused or failed here.
mint_admin() {
  if ! gh_app_auth; then
    echo "the GitHub App's key could not sign" >&2
    exit 1
  fi
  local rc=0
  gh_installation "$ACCOUNT_ID" "$ACCOUNT" || rc=$?
  case "$rc" in
  0) ;;
  2) refuse "$GH_REASON" ;;
  *) refuse "GitHub could not be asked: $GH_ERROR" ;;
  esac
  jq -cn --arg repo "$REPO" \
    '{permissions: {administration: "write", actions: "read", metadata: "read"}, repositories: [$repo]}' >"$GH_TMP/want.json"
  if ! gh_mint "$GH_TMP/want.json"; then
    # 422 is GitHub's answer for a repository the installation does not hold.
    if [ "$GH_STATUS" = 422 ]; then
      refuse "the GitHub App is not installed on $ACCOUNT/$REPO, or was not granted Administration there (accept the new permission in the App's installation on GitHub)"
    fi
    refuse "GitHub could not be asked: $GH_ERROR"
  fi
  jq -j '.token' "$GH_TMP/token.json" | gh_write_config "$GH_TMP/token.curlrc" ||
    refuse "GitHub's token could not be used"
}

# The token dies with the run, whatever the call said.
drop_token() {
  gh_revoke "$GH_TMP/token.json" || echo "the token could not be revoked; it expires within the hour" >&2
}

case "$OP" in
jit)
  NAME="$(jq -r '.name // "" | strings' <<<"$PAYLOAD")"
  # The agent's own rule for a runner's name (agent node/runners/model.rs
  # check_name): it names a directory and a launchd job there.
  case "$NAME" in
  *[!A-Za-z0-9._-]* | "" | .* | _* | -* | *..*) refuse "refusing runner name '$NAME'" ;;
  esac
  [ "${#NAME}" -le 64 ] || refuse "refusing a runner name of ${#NAME} characters"
  if ! jq -e '
      (.labels | type) == "array" and (.labels | length) >= 1 and (.labels | length) <= 10
      and all(.labels[]; type == "string" and test("^[A-Za-z0-9._-]{1,64}$"))
    ' <<<"$PAYLOAD" >/dev/null; then
    refuse "refusing the runner's labels: 1 to 10 of letters, digits, '.', '_' and '-'"
  fi

  WORKFLOW_RUN="$(jq -r '.run // "" | tostring' <<<"$PAYLOAD")"
  [[ "$WORKFLOW_RUN" =~ ^[0-9]{1,15}$ ]] || refuse "refusing run '$WORKFLOW_RUN'"

  mint_admin
  # Whose code the run is, as GitHub says it.
  if ! gh_api GET "/repos/$ACCOUNT/$REPO/actions/runs/$WORKFLOW_RUN" "$GH_TMP/token.curlrc"; then
    drop_token
    refuse "GitHub could not be asked: $GH_ERROR"
  fi
  if [ "$GH_STATUS" != 200 ]; then
    drop_token
    refuse "GitHub did not show run $WORKFLOW_RUN of $ACCOUNT/$REPO (HTTP $GH_STATUS)"
  fi
  if ! jq -e '
      (.event | IN("push", "workflow_dispatch", "schedule", "release"))
      and (.repository.id | type) == "number"
      and .head_repository.id == .repository.id
    ' "$GH_TMP/body" >/dev/null 2>&1; then
    drop_token
    refuse "run $WORKFLOW_RUN of $ACCOUNT/$REPO was not started by a push from the repository's own code, so it gets no runner"
  fi
  jq -c --arg name "$NAME" \
    '{name: $name, runner_group_id: 1, labels: .labels, work_folder: "_work"}' \
    <<<"$PAYLOAD" >"$GH_TMP/jit-request.json"
  if ! gh_api POST "/repos/$ACCOUNT/$REPO/actions/runners/generate-jitconfig" \
    "$GH_TMP/token.curlrc" "$GH_TMP/jit-request.json"; then
    drop_token
    refuse "GitHub could not be asked: $GH_ERROR"
  fi
  if [ "$GH_STATUS" != 201 ]; then
    MESSAGE="$(gh_message)"
    drop_token
    refuse "GitHub refused to register $NAME on $ACCOUNT/$REPO: $MESSAGE"
  fi
  # The config goes from GitHub's answer to the published file through jq's
  # stdin and stdout alone: never an argument, never a log line.
  if ! jq -e '(.encoded_jit_config | type) == "string" and (.runner.id | type) == "number"' \
    "$GH_TMP/body" >/dev/null 2>&1; then
    drop_token
    refuse "GitHub's answer carried no runner config"
  fi
  cp -- "$GH_TMP/body" "$GH_TMP/jit.json"
  drop_token
  jq -c --arg name "$NAME" --arg repo "$REPO" --arg at "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    '{version: 1, name: $name, repo: $repo, runnerId: .runner.id, jitconfig: .encoded_jit_config, at: $at}' \
    "$GH_TMP/jit.json" | write_json_atomic "$OUT_DIR/$RUN.json" 0400
  verb_done "registered $NAME on $ACCOUNT/$REPO"
  ;;
remove)
  RUNNER="$(jq -r '.runner // "" | tostring' <<<"$PAYLOAD")"
  [[ "$RUNNER" =~ ^[0-9]{1,15}$ ]] || refuse "refusing runner id '$RUNNER'"
  mint_admin
  if ! gh_api DELETE "/repos/$ACCOUNT/$REPO/actions/runners/$RUNNER" "$GH_TMP/token.curlrc"; then
    drop_token
    refuse "GitHub could not be asked: $GH_ERROR"
  fi
  STATUS="$GH_STATUS"
  MESSAGE="$(gh_message)"
  drop_token
  case "$STATUS" in
  204) verb_done "removed runner $RUNNER from $ACCOUNT/$REPO" ;;
  # Already gone: a runner that took its job removes itself.
  404) verb_done "runner $RUNNER is not registered on $ACCOUNT/$REPO" ;;
  *) refuse "GitHub refused to remove runner $RUNNER from $ACCOUNT/$REPO: $MESSAGE" ;;
  esac
  ;;
*)
  refuse "refusing op '$OP'"
  ;;
esac
