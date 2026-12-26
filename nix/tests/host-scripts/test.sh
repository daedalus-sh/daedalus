# shellcheck shell=bash disable=SC2016,SC2034
# (check() evaluates its condition, so the variables in it are single-quoted
# on purpose and read there.)
#
# The root verbs' git and rollback behaviour, run for real against temp
# repositories. Nothing here is root: the agents' privilege drop (setpriv) is
# stubbed to run the command as the caller, and nix, nixos-rebuild, curl and gpg
# are stubs that record or fake what they would have done. Each case is the
# regression test for a bug that cost, or could have cost, the operator's
# work. Expects HOST (the agents' host/ directory), RUNNER
# (platform/runner/nixos.sh) and NIX (this nix/ tree) in the environment.
set -euo pipefail

T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
export HOME="$T/home"
mkdir -p "$HOME" "$T/bin"
git config --global user.name test
git config --global user.email test@example.org
git config --global init.defaultBranch main

# A stub command on PATH, from stdin: its shebang is this bash, since the
# build sandbox has no /usr/bin/env.
stub() {
  { echo "#!$BASH"; cat; } >"$T/bin/$1"
  chmod +x "$T/bin/$1"
}

# setpriv without the privilege: drop its options, run the command.
stub setpriv <<'EOF'
while [ "$#" -gt 0 ] && [ "${1#--}" != "$1" ]; do shift; done
exec "$@"
EOF
export PATH="$T/bin:$PATH"

OPERATOR_USER="$(id -un)"
OPERATOR_GROUP="$(id -gn)"
ENV_BIN="$(command -v env)"
GIT="$(command -v git)"
export OPERATOR_USER OPERATOR_GROUP ENV_BIN GIT OPERATOR_HOME="$HOME" SETPRIV="$T/bin/setpriv"
export GIT_EMAIL=box@example.org GIT_OPERATOR_NAME=op GIT_OPERATOR_EMAIL=op@example.org
export HOSTNAME=testhost

# An agent as mkAgent assembles it: the given lines, then the host files.
agent() {
  local out="$1" head="$2"
  shift 2
  { printf '%s\n' "$head"; for f in "$@"; do cat "$HOST/$f"; done; } >"$out"
}

fails=0
check() {
  if eval "$2"; then echo "ok   - $1"; else echo "FAIL - $1"; fails=$((fails + 1)); fi
}

# A tree's whole state: HEAD, the index, the work tree, untracked files.
tree_state() {
  git -C "$1" rev-parse HEAD
  git -C "$1" status --porcelain=v1 --untracked-files=all
  git -C "$1" diff --cached --binary
  git -C "$1" diff --binary
  (cd "$1" && find . -path ./.git -prune -o -type f -print0 | sort -z | xargs -0 sha256sum)
}

# ── 2. site_commit commits only the files it is named ─────────────────────
echo "# site_commit: named files only"
R="$T/repo"
mkdir -p "$R/site/vault"
git init -q "$R"
echo '{"apps":1}' >"$R/site/apps.json"
echo sealed-1 >"$R/site/vault/x.sops"
git -C "$R" add -A
git -C "$R" commit -qm init
echo '{"apps":2}' >"$R/site/apps.json"
echo sealed-2 >"$R/site/vault/x.sops"
git -C "$R" add -A
(
  # shellcheck disable=SC1091
  source "$HOST/lib.sh"
  # shellcheck disable=SC1091
  source "$HOST/site-lib.sh"
  SITE_DIR="$R/site"
  site_commit "secrets: x" test vault/x.sops >/dev/null
)
check "the commit holds the named file" '[ "$(git -C "$R" show --name-only --format= HEAD)" = "site/vault/x.sops" ]'
check "the other staged file is still staged, uncommitted" \
  '[ "$(git -C "$R" diff --cached --name-only)" = "site/apps.json" ]'

# agent/updates/src/tests.rs holds `asked_by` to the same table.
echo "# commit_actor: who asked, in one line and never an address"
named() (
  # shellcheck disable=SC1091
  source "$HOST/site-lib.sh"
  [ "$(commit_actor "$1")" = "$2" ]
)
check "a person is named as they sign in" 'named alice alice && named daedalus daedalus'
check "a device and an MCP token are named as such" \
  'named "node:Kitchen iPad" "Kitchen iPad (device)" && named mcp:laptop "laptop (MCP)" && named "mcp:a: b" "a: b (MCP)"'
check "no address is written" 'named mcp:me@example.org "me (MCP)" && named @example.org unnamed && named node: "unnamed (device)"'
check "a name cannot add a line to the message" 'named "mcp:x"$'"'"'\n'"'"'"Apply: 9" "x Apply: 9 (MCP)"'

# ── 3. the Apply's steps: each does what it is told, and answers ──────────
# The decisions are the adapter's (agent controller/apply_run.rs, its tests);
# host/apply-run.sh acts, one effect per call. These run the real steps
# against a temp repository: a write is backed up and put back by name, a
# failed build answers with the log's tail, and the facts the base check
# reads are the file's digest and HEAD.
echo "# apply: the steps"
R="$T/conf"
mkdir -p "$R/site"
git init -q "$R"
echo '{"apps":"old"}' >"$R/site/apps.json"
echo "{ }" >"$R/other.nix"
git -C "$R" add -A
git -C "$R" commit -qm init
echo "{ edited = true; }" >"$R/other.nix"
head_before="$(git -C "$R" rev-parse HEAD)"
A="$T/apply2"
mkdir -p "$A" "$T/prev"
printf '%s' '{"files":{"apps.json":"{\"apps\":\"new\"}\n"}}' >"$A/payload"

# The real runner (platform/runner/nixos.sh) over stubs of what it runs.
{ echo "#!$BASH"; echo "set -euo pipefail"; cat "$RUNNER"; } >"$T/bin/fleet-runner"
chmod +x "$T/bin/fleet-runner"
stub nix <<'EOF'
echo "nix $*" >>"$CALLS"
echo "warning: from nix" >&2
echo '{"version":1,"machine":"testhost","apps":{}}'
EOF
stub nixos-rebuild <<'EOF'
echo "$*" >>"$CALLS"
[ "$1" != build ] || { echo "error: the build failed (test)"; exit 1; }
EOF
export CALLS="$T/rebuild-calls"
: >"$CALLS"

agent "$T/apply-run.sh" "VAULT_APP_SECRETS=(); quiet_begin() { :; }; quiet_end() { :; }" lib.sh site-lib.sh apply-run.sh
# $1 the effect; the reply is printed.
step() {
  VERBS_DIR="$A" PREV_DIR="$T/prev" FLAKE="$R" SITE_DIR="$R/site" ENGINE_CLONE="$T/none" PAYLOAD="$A/payload" \
    REQ_ID=bbbb2 STARTED_AT=now bash "$T/apply-run.sh" --step <<<"$1" 2>>"$T/apply.out"
}
facts="$(step '{"step":"facts"}')"
check "facts: HEAD, the digest of each base file, apps.json's bytes" \
  '[ "$(jq -r .value.head <<<"$facts")" = "$head_before" ] && [ "$(jq -r ".value.digests[\"apps.json\"]" <<<"$facts")" = "$(sha256sum <"$R/site/apps.json" | cut -d" " -f1)" ] && [ "$(jq -r ".value.digests[\"site.json\"]" <<<"$facts")" = absent ] && [ "$(jq -r .value.apps <<<"$facts")" = "{\"apps\":\"old\"}" ]'
check "backup, then put the payload's bytes" \
  '[ "$(step "{\"step\":\"backup\",\"name\":\"apps.json\"}")" = "{\"reply\":\"ok\"}" ] && [ "$(step "{\"step\":\"put\",\"name\":\"apps.json\"}")" = "{\"reply\":\"ok\"}" ] && [ "$(cat "$R/site/apps.json")" = "{\"apps\":\"new\"}" ]'
check "stage, and the changes say the file moved" \
  '[ "$(step "{\"step\":\"stage\",\"names\":[\"apps.json\"]}")" = "{\"reply\":\"ok\"}" ] && step "{\"step\":\"changes\",\"names\":[\"apps.json\"]}" | jq -e ".value.unchanged == false and .value.toplevel != \"\"" >/dev/null'
step '{"step":"log-reset"}' >/dev/null
plan="$(step '{"step":"plan","engine":false}')"
check "the plan is the reply, and what nix says is in the log" \
  '[ "$(jq -r .value.machine <<<"$plan")" = testhost ] && grep -q "from nix" "$A/apply-last.log" && ! grep -q testhost "$A/apply-last.log"'
check "it is asked of this machine alone" \
  'grep -qxF "nix eval --json $R#nixosConfigurations.\"testhost\".config.fleet.plans.\"testhost\"" "$CALLS"'
: >"$CALLS"
built="$(step '{"step":"check","engine":false}')"
check "a failed build answers err with the log's tail" \
  'jq -e ".reply == \"err\" and (.value | contains(\"the build failed\"))" <<<"$built" >/dev/null'
check "the runner only ever built" '[ "$(cat "$CALLS")" = "build --flake $R#testhost" ]'
: >"$CALLS"
step '{"step":"apply","action":"test","engine":true}' >/dev/null
step '{"step":"undo","action":"switch","engine":false}' >/dev/null
check "apply with the engine clone leaves the lock alone; undo activates the files as they are" \
  '[ "$(cat "$CALLS")" = "test --flake $R#testhost --override-input daedalus path:$T/none --no-write-lock-file
switch --flake $R#testhost" ]'
: >"$CALLS"
check "the runner takes no verb it does not know" \
  '! fleet-runner apply build "$R" 2>/dev/null && ! fleet-runner undo boot "$R" 2>/dev/null && ! fleet-runner check 2>/dev/null && [ ! -s "$CALLS" ]'
step '{"step":"restore","name":"apps.json"}' >/dev/null
check "nothing was committed" '[ "$(git -C "$R" rev-parse HEAD)" = "$head_before" ]'
check "apps.json is back, index and work tree" \
  '[ "$(cat "$R/site/apps.json")" = "{\"apps\":\"old\"}" ] && git -C "$R" diff --quiet HEAD -- site'
check "the unrelated edit is untouched" '[ "$(cat "$R/other.nix")" = "{ edited = true; }" ]'
check "the engine override is off without the key, and no clone is named" \
  '[ "$(step "{\"step\":\"override\"}")" = "{\"reply\":\"value\",\"value\":{\"on\":false,\"clone\":false}}" ]'
check "an unknown step is no answer" '! step "{\"step\":\"rm\"}" >/dev/null'
# What the adapter calls "put back" rests on these three answers.
step '{"step":"backup","name":"apps.json"}' >/dev/null
step '{"step":"put","name":"apps.json"}' >/dev/null
touch "$R/.git/index.lock"
check "a git add that is refused answers err" \
  '[ "$(step "{\"step\":\"stage\",\"names\":[\"apps.json\",\"absent.json\"]}" | jq -r .reply)" = err ]'
check "the bytes come back under a locked index that never moved: ok" \
  '[ "$(step "{\"step\":\"restore\",\"name\":\"apps.json\"}" | jq -r .reply)" = ok ] && [ "$(cat "$R/site/apps.json")" = "{\"apps\":\"old\"}" ]'
rm "$R/.git/index.lock"
step '{"step":"put","name":"apps.json"}' >/dev/null
step '{"step":"stage","names":["apps.json"]}' >/dev/null
printf '#!%s\nexit 1\n' "$BASH" >"$R/.git/hooks/pre-commit"
chmod +x "$R/.git/hooks/pre-commit"
check "a commit git refuses answers err, never HEAD's hash" \
  '[ "$(step "{\"step\":\"commit\",\"subject\":\"s\",\"actor\":\"a\",\"names\":[\"apps.json\"],\"trailer\":\"t\"}" | jq -r .reply)" = err ]'
rm "$R/.git/hooks/pre-commit"
touch "$R/.git/index.lock"
check "a restore the index does not follow answers err" \
  '[ "$(step "{\"step\":\"restore\",\"name\":\"apps.json\"}" | jq -r .reply)" = err ]'
rm "$R/.git/index.lock"
step '{"step":"restore","name":"apps.json"}' >/dev/null
rm -f "$T/prev/apps.json" "$T/prev/apps.json.absent"
check "a restore with no previous bytes answers err" \
  '[ "$(step "{\"step\":\"restore\",\"name\":\"apps.json\"}" | jq -r .reply)" = err ]'
check "apps.json is as it was" 'git -C "$R" diff --quiet HEAD -- site'

# The check after an activation: units down now and not before, and apps
# that do not answer under 500.
echo "# apply: the check after the switch"
stub systemctl <<'EOF'
printf '%s\n' "old.service loaded failed failed Old" "podman-x.service loaded activating auto-restart X"
EOF
stub curl <<'EOF'
case "$*" in *good.example*) printf 302 ;; *bad.example*) printf 502 ;; *) printf 000; exit 7 ;; esac
EOF
check "units down before the switch are listed" \
  '[ "$(step "{\"step\":\"observe\",\"known\":[],\"probes\":[],\"settle\":false}" | jq -c .value)" = "{\"down\":[\"old.service\",\"podman-x.service\"],\"silent\":[]}" ]'
observe() { LAN_IP=192.0.2.1 HEALTH_SETTLE=0 HEALTH_WAIT="${HEALTH_WAIT:-0}" step "$1" | jq -c .value; }
check "only what is new is named, and an app that answers is not" \
  '[ "$(observe "{\"step\":\"observe\",\"settle\":true,\"known\":[\"old.service\"],\"probes\":[{\"name\":\"good\",\"host\":\"good.example\",\"path\":\"/\"},{\"name\":\"bad\",\"host\":\"bad.example\",\"path\":\"/h\"},{\"name\":\"gone\",\"host\":\"gone.example\",\"path\":\"/\"}]}")" = "{\"down\":[\"podman-x.service\"],\"silent\":[\"bad\",\"gone\"]}" ]'
check "all well: nothing is named, at the first look" \
  '[ "$(HEALTH_WAIT=600 observe "{\"step\":\"observe\",\"settle\":true,\"known\":[\"old.service\",\"podman-x.service\"],\"probes\":[]}")" = "{\"down\":[],\"silent\":[]}" ]'
stub systemctl <<'EOF'
exit 1
EOF
check "a systemctl that fails is no answer" '! step "{\"step\":\"observe\",\"known\":[],\"probes\":[],\"settle\":false}" >/dev/null'
rm "$T/bin/systemctl" "$T/bin/curl"

# ── the runner is the only one ────────────────────────────────────────────
# Comments, words for a person and the guard that looks for the process
# aside, no script or unit runs nixos-rebuild but the runner.
echo "# nixos-rebuild: the runner alone"
callers="$(grep -rnE 'nixos-rebuild' "$NIX" --include='*.sh' --include='*.nix' --exclude-dir=tests |
  grep -vE ':[0-9]+:[[:space:]]*#|\\`nixos-rebuild|pgrep |description = ' || true)"
check "only platform/runner names it" '[ -n "$callers" ] && ! grep -v "/platform/runner/" <<<"$callers"'

# ── 4. as_operator under a unit that already runs as the operator ─────────
# Not root, so nothing to drop: the command runs as it is, setpriv never
# (the real one's --init-groups fails without CAP_SETGID).
echo "# as_operator: not root"
stub setpriv-refuses <<'EOF'
echo "setpriv called" >&2
exit 1
EOF
agent "$T/as-op.sh" 'set -euo pipefail' lib.sh
echo 'as_operator "$BASH" -c "echo ran"; as_operator false || echo "status kept"' >>"$T/as-op.sh"
out="$(SETPRIV="$T/bin/setpriv-refuses" bash "$T/as-op.sh" 2>&1)" || true
check "the command runs, setpriv does not" '[ "$out" = "$(printf "ran\nstatus kept")" ]'

# ── 5. a refusal is one structured journal entry, and exit 0 ──────────────
# The root helper reads a run's outcome from DAEDALUS_OUTCOME, matched by
# the unit's invocation (agent src/controller/root/mod.rs): never from a line's text.
# `daedalus-agent outcome` sends the entry (agent src/controller/root/outcome.rs, which
# has its own tests); the stub records what lib.sh hands it, and prints the
# words as the binary does.
echo "# outcome: refuse"
stub daedalus-agent <<'EOF'
[ "$1" = outcome ] || exit 2
printf 'DAEDALUS_OUTCOME=%s\nDAEDALUS_DETAIL=%s\n' "$2" "$3" >>"$LOGGED"
printf '%s\n' "$3"
EOF
export LOGGED="$T/logged"
: >"$LOGGED"
agent "$T/refuse.sh" 'set -euo pipefail' lib.sh
printf '%s\n' 'refuse "an apply is running' 'twice over"' 'echo "not reached"' >>"$T/refuse.sh"
rc=0
out="$(bash "$T/refuse.sh" 2>&1)" || rc=$?
check "a refusal exits 0" '[ "$rc" -eq 0 ]'
check "and stops the run" '! grep -q "not reached" <<<"$out"'
check "the entry says refused, with the words" \
  'grep -qx "DAEDALUS_OUTCOME=refused" "$LOGGED" && [ "$(sed -n "2,3p" "$LOGGED")" = "$(printf "DAEDALUS_DETAIL=an apply is running\ntwice over")" ]'
: >"$LOGGED"
agent "$T/done.sh" 'set -euo pipefail' lib.sh
echo 'verb_done "rebooting"; echo after' >>"$T/done.sh"
out="$(INVOCATION_ID=inv2 bash "$T/done.sh" 2>&1)"
check "done goes on, and says done" \
  '[ "$out" = "$(printf "rebooting\nafter")" ] && grep -qx "DAEDALUS_OUTCOME=done" "$LOGGED"'

# ── 6. the build reads its request from the run file, and only there ───────
# The root helper hands it over as the `request` credential; an id that could
# name a path is refused before anything is made of it.
echo "# build: the request is the run file's payload"
B="$T/build"
mkdir -p "$B/creds" "$B/verbs"
agent "$T/build.sh" "VERBS_DIR=$B/verbs NPM_MIRROR_HOST= SETPRIV=setpriv BUILD_USER=nobody BUILD_GROUP=nogroup" \
  lib.sh build.sh build-stages/states.sh build-stages/helpers.sh build-stages/0-request.sh
rc=0
out="$(bash "$T/build.sh" 2>&1)" || rc=$?
check "no credential: the run fails, saying why" '[ "$rc" -eq 1 ] && grep -q "no request credential" <<<"$out"'
jq -n '{id: "r1", verb: "build", selectors: {}, payload: ({version: 1, id: "../etc"} | tojson)}' >"$B/creds/request"
rc=0
out="$(CREDENTIALS_DIRECTORY="$B/creds" bash "$T/build.sh" 2>&1)" || rc=$?
check "a path-shaped build id is refused" '[ "$rc" -eq 1 ] && grep -q "no usable build id" <<<"$out"'
check "and nothing is published" '[ -z "$(ls -A "$B/verbs")" ]'

# ── 6b. a run that ended before the build published answers for its build ──
# The fence check (ExecStartPre) refusing the start runs no build.sh at all:
# the reaper publishes the failure under the request's build id, so the build
# is not left queued with no words.
echo "# build-reaper: a run that never started"
mkdir -p "$B/reaper"
agent "$T/reaper.sh" "STATUS=$B/reaper/build-status.json LOG_DIR=$B/reaper WORK_ROOT=$B/reaper SETPRIV=setpriv BUILD_USER=nobody BUILD_GROUP=nogroup" \
  lib.sh build-stages/states.sh build-reaper.sh
echo '{"version":1,"id":"0ld1","state":"succeeded","phase":"done"}' >"$B/reaper/build-status.json"
jq -n '{id: "r2", verb: "build", selectors: {}, payload: ({version: 1, id: "abc123", app: "chismed", sha: "deadbeef"} | tojson)}' >"$B/creds/request"
SERVICE_RESULT=success CREDENTIALS_DIRECTORY="$B/creds" bash "$T/reaper.sh"
check "a clean run leaves the status alone" 'jq -e ".id == \"0ld1\"" "$B/reaper/build-status.json" >/dev/null'
SERVICE_RESULT=exit-code CREDENTIALS_DIRECTORY="$B/creds" bash "$T/reaper.sh"
check "a failed start fails its own build, saying the builder may be unfenced" \
  'jq -e ".id == \"abc123\" and .app == \"chismed\" and .state == \"failed\" and (.error | test(\"unfenced\"))" "$B/reaper/build-status.json" >/dev/null'

# ── 7. a cancel stops only the named app's build ──────────────────────────
echo "# build-cancel"
stub systemctl <<'EOF'
echo "$*" >>"$CALLS"
EOF
: >"$CALLS"
: >"$LOGGED"
agent "$T/cancel.sh" "STATUS=$B/verbs/build-status.json" \
  lib.sh build-stages/states.sh build-cancel.sh
echo '{"id":"0b6f3c1e-8a2d","app":"blog","state":"building"}' >"$B/verbs/build-status.json"
mkdir -p "$B/cancel"
cancel_run() {
  jq -n --arg a "$1" '{id: "c1", verb: "build-cancel", selectors: {app: $a}}' >"$B/cancel/request"
  CREDENTIALS_DIRECTORY="$B/cancel" bash "$T/cancel.sh" >/dev/null 2>&1
}
rc=0
cancel_run shop || rc=$?
check "another app's build is refused, exit 0, nothing stopped" \
  '[ "$rc" -eq 0 ] && grep -qx "DAEDALUS_OUTCOME=refused" "$LOGGED" && [ ! -s "$CALLS" ]'
: >"$LOGGED"
cancel_run "blog/.." || true
check "a name that is not an app name is refused, nothing stopped" \
  'grep -qx "DAEDALUS_OUTCOME=refused" "$LOGGED" && [ ! -s "$CALLS" ]'
cancel_run blog
check "its own is stopped, whatever run it is" '[ "$(cat "$CALLS")" = "stop daedalus-build@*.service" ]'

# ── 12. the nodes' DHCP lines: kept, copied, and nothing else let through ──
echo "# nodes-dhcp"
N="$T/nodes"
mkdir -p "$N/creds" "$N/verbs" "$N/run"
agent "$T/nodes.sh" "STORE=$N/verbs/nodes-dhcp-hosts DST=$N/run/dhcp-hosts PIHOLE=0" \
  lib.sh nodes-dhcp.sh
nodes_run() {
  jq -n --arg b "$1" '{id: "n1", verb: "nodes-dhcp", selectors: {}, payload: $b}' >"$N/creds/request"
  CREDENTIALS_DIRECTORY="$N/creds" bash "$T/nodes.sh" >/dev/null 2>&1
}
: >"$LOGGED"
stub install <<'EOF'
# Without the root to chown: drop -o/-g, keep the rest.
args=()
while [ "$#" -gt 0 ]; do
  case "$1" in -o | -g) shift 2 ;; *) args+=("$1"); shift ;; esac
done
exec "$(dirname "$(command -v cat)")/install" "${args[@]}"
EOF
nodes_run "aa:bb:cc:dd:ee:01,gaming-pc"$'\n'"aa:bb:cc:dd:ee:02,192.168.0.9,mac" || true
check "the lines are kept and handed to the resolver" \
  '[ "$(cat "$N/run/dhcp-hosts")" = "$(printf "aa:bb:cc:dd:ee:01,gaming-pc\naa:bb:cc:dd:ee:02,192.168.0.9,mac")" ] && cmp -s "$N/run/dhcp-hosts" "$N/verbs/nodes-dhcp-hosts"'
: >"$LOGGED"
rc=0
nodes_run "aa:bb:cc:dd:ee:01,gaming-pc"$'\n'"dhcp-option=3,10.0.0.1" || rc=$?
check "a dnsmasq option is refused, and the last good copy stays" \
  '[ "$rc" -eq 0 ] && grep -qx "DAEDALUS_OUTCOME=refused" "$LOGGED" && grep -q "192.168.0.9" "$N/run/dhcp-hosts"'
rm -f "$N/run/dhcp-hosts"
bash "$T/nodes.sh" >/dev/null 2>&1
check "at boot the kept copy goes back to the resolver" 'cmp -s "$N/run/dhcp-hosts" "$N/verbs/nodes-dhcp-hosts"'
rm -f "$T/bin/install"

# ── 13. the build authorizes its app from the STAGED registry ─────────────
# The index, read through git: not the work tree, and nothing at all outside
# a work tree. (host/build.sh, "which apps it builds".)
echo "# build: the registry entry is read from the index"
G="$T/reg"
mkdir -p "$G/site"
git init -q "$G"
echo '{"apps":{"blog":{"stage":"lab","awaitingImage":true},"shop":{"sourceMode":"local"},"bad":1}}' >"$G/site/apps.json"
git -C "$G" add -A
agent "$T/entry.sh" "set -euo pipefail; SITE_DIR=$G/site MAX_REGISTRY_BYTES=65536" lib.sh build-stages/helpers.sh
echo 'registry_entry "$1"' >>"$T/entry.sh"
echo '{"apps":{"blog":{},"evil":{}}}' >"$G/site/apps.json"
check "a staged entry is read, with its marker" '[ "$(bash "$T/entry.sh" blog | jq -r .awaitingImage)" = true ]'
check "a name only the work tree holds is not" '[ -z "$(bash "$T/entry.sh" evil)" ]'
check "nor an entry that is not an object" '[ -z "$(bash "$T/entry.sh" bad)" ]'
agent "$T/entry2.sh" "set -euo pipefail; SITE_DIR=$T/apply MAX_REGISTRY_BYTES=65536" lib.sh build-stages/helpers.sh
echo 'registry_entry "$1"' >>"$T/entry2.sh"
check "outside a work tree there is no registry" '[ -z "$(bash "$T/entry2.sh" blog)" ]'

# ── 14. register commits awaiting entries, and nothing else ───────────────
echo "# register"
S="$T/regconf"
mkdir -p "$S/site" "$S/creds" "$S/verbs" "$S/prev"
git init -q "$S"
printf '%s\n' '{"schemaVersion":2,"apps":{"iris":{"stage":"live","postgres":true}}}' >"$S/site/apps.json"
echo "{ }" >"$S/other.nix"
git -C "$S" add -A
git -C "$S" commit -qm init
echo "{ edited = true; }" >"$S/other.nix"
agent "$T/register.sh" "VERBS_DIR=$S/verbs PREV_DIR=$S/prev SITE_DIR=$S/site LOCKFILE=$T/rebuild.lock SITE_LOCK=$T/site.lock" \
  lib.sh site-lib.sh register.sh
register_run() {
  jq -n --arg f "$1" --argjson c "${2:-true}" \
    '{id: "r9", verb: "register", selectors: {}, payload: ({commit: $c, summary: "lintel: new", actor: "test", files: {"apps.json": $f}} | tojson)}' \
    >"$S/creds/request"
  CREDENTIALS_DIRECTORY="$S/creds" bash "$T/register.sh" >"$T/register.out" 2>&1
}
head0="$(git -C "$S" rev-parse HEAD)"
rc=0
register_run "$(printf '%s\n' '{"schemaVersion":2,"apps":{"iris":{"postgres":true,"stage":"live"},"lintel":{"stage":"lab","awaitingImage":true}}}')" || rc=$?
check "an awaiting entry is committed, iris reordered but unchanged" \
  '[ "$rc" -eq 0 ] && jq -e ".state == \"done\" and .phase == \"complete\"" "$S/verbs/register-status.json" >/dev/null && [ "$(git -C "$S" show HEAD:site/apps.json | jq -r .apps.lintel.awaitingImage)" = true ]'
check "the commit holds apps.json alone, and the unrelated edit is untouched" \
  '[ "$(git -C "$S" diff --name-only HEAD~1 HEAD)" = site/apps.json ] && [ "$(git -C "$S" log -1 --format=%s)" = "apps: lintel: new" ] && [ "$(cat "$S/other.nix")" = "{ edited = true; }" ]'
head1="$(git -C "$S" rev-parse HEAD)"
before="$(cat "$S/site/apps.json")"
refused() {
  local rc=0
  register_run "$1" || rc=$?
  [ "$rc" -ne 0 ] && jq -e ".state == \"failed\" and .phase == \"validating\"" "$S/verbs/register-status.json" >/dev/null &&
    [ "$(git -C "$S" rev-parse HEAD)" = "$head1" ] && [ "$(cat "$S/site/apps.json")" = "$before" ]
}
check "a change to a running app is refused, nothing written" \
  'refused "{\"schemaVersion\":2,\"apps\":{\"iris\":{\"stage\":\"off\",\"postgres\":true},\"lintel\":{\"stage\":\"lab\",\"awaitingImage\":true}}}"'
check "a new entry that does not await its image is refused" \
  'refused "{\"schemaVersion\":2,\"apps\":{\"iris\":{\"stage\":\"live\",\"postgres\":true},\"lintel\":{\"stage\":\"lab\"}}}"'
check "a name that is not an app name is refused" \
  'refused "{\"schemaVersion\":2,\"apps\":{\"iris\":{\"stage\":\"live\",\"postgres\":true},\"Bad/..\":{\"awaitingImage\":true}}}"'
check "another schema version is refused" \
  'refused "{\"schemaVersion\":3,\"apps\":{\"iris\":{\"stage\":\"live\",\"postgres\":true}}}"'
migrated="$(jq -c '. + {managedBy: "daedalus", version: 1}' <<<"$before")"
check "a register cannot migrate the file even if all the entries are unchanged" 'refused "$migrated"'
check "bytes that are not JSON are refused" 'refused "not json"'
rc=0
register_run "$(printf '%s\n' '{"schemaVersion":2,"apps":{"iris":{"stage":"live","postgres":true}}}')" false || rc=$?
check "an awaiting entry may go again; with commits off it is staged, not committed" \
  '[ "$rc" -eq 0 ] && [ "$(git -C "$S" rev-parse HEAD)" = "$head1" ] && [ "$(git -C "$S" show :site/apps.json | jq -r ".apps | keys | join(\",\")")" = iris ]'

# ── 15. nodes-file: the controller is the one writer of site/nodes.json ────
# Wave 6.3.3. The bytes are the real renderer's (the fixture the
# controller-core parity test holds: the app's renderNodesFile, which the Rust
# render matches byte for byte); git is real. Each case is one of the card's:
# a concurrent policy commit, a pin update in between, a stale Apply and a
# draft held open across a policy edit, an interrupted commit, and an
# unexpected dirty path.
echo "# nodes-file"
N="$T/nodesconf"
NP="$T/nodesprev"
mkdir -p "$N/site" "$N/creds" "$N/verbs" "$NP"
git init -q "$N"
fixture() { jq -j --arg k "$1" '.[$k].bytes' "$NODES_FIXTURE" >"$T/nodes-$1.json"; }
for k in empty hostnames states policies; do fixture "$k"; done
V1="$T/nodes-policies.json" V2="$T/nodes-states.json" V3="$T/nodes-hostnames.json" V4="$T/nodes-empty.json"
sha() { sha256sum <"$1" | cut -d' ' -f1; }
committed_sha() { git -C "$N" show HEAD:site/nodes.json | sha256sum | cut -d' ' -f1; }
cp "$V1" "$N/site/nodes.json"
printf '%s\n' '{"schemaVersion":2,"apps":{"iris":{"stage":"live"}}}' >"$N/site/apps.json"
printf '%s\n' '{"images":{"pg":{"tag":"17.1"}}}' >"$N/site/images.lock.json"
echo "{ }" >"$N/other.nix"
git -C "$N" add -A
git -C "$N" commit -qm init
echo "{ edited = true; }" >"$N/other.nix"
agent "$T/nodes-file.sh" "PREV_DIR=$NP SITE_DIR=$N/site LOCKFILE=$T/rebuild.lock SITE_LOCK=$T/site.lock" \
  lib.sh site-lib.sh nodes-file.sh
# nf_run FILE BASE: one run of the verb; its outcome entry in $T/nf.outcome.
nf_run() {
  jq -n --rawfile f "$1" --arg s "$(sha "$1")" --arg b "$2" \
    '{id: "n1", verb: "nodes-file", selectors: {}, payload: ({actor: "test", summary: "desk: lemonade on", base: $b, sha256: $s, file: $f} | tojson)}' \
    >"$N/creds/request"
  : >"$LOGGED"
  local rc=0
  CREDENTIALS_DIRECTORY="$N/creds" bash "$T/nodes-file.sh" >"$T/nf.out" 2>&1 || rc=$?
  sed -n 's/^DAEDALUS_OUTCOME=//p; s/^DAEDALUS_DETAIL=//p' "$LOGGED" | paste -sd' ' >"$T/nf.outcome"
  return "$rc"
}
said() { grep -q -- "$1" "$T/nf.outcome"; }

h0="$(git -C "$N" rev-parse HEAD)"
nf_run "$V2" "$(sha "$V1")"
check "a policy change is committed, its outcome names the commit" \
  'said "^done committed $(git -C "$N" rev-parse HEAD)$" && [ "$(committed_sha)" = "$(sha "$V2")" ]'
check "the commit holds site/nodes.json alone; the unrelated edit is untouched" \
  '[ "$(git -C "$N" diff --name-only "$h0" HEAD)" = site/nodes.json ] && [ "$(git -C "$N" log -1 --format=%s)" = "nodes: desk: lemonade on" ] && [ "$(cat "$N/other.nix")" = "{ edited = true; }" ]'
h1="$(git -C "$N" rev-parse HEAD)"
nf_run "$V2" "$(sha "$V2")"
check "the same bytes again: unchanged, no commit" 'said "^done unchanged$" && [ "$(git -C "$N" rev-parse HEAD)" = "$h1" ]'

# Two policy edits read the same base; the first commits, the second is stale
# and, read again, commits on top. Nothing of the first is lost.
base="$(sha "$V2")"
nf_run "$V3" "$base"
h2="$(git -C "$N" rev-parse HEAD)"
nf_run "$V1" "$base"
check "a concurrent policy commit: the second writer is refused stale, the first's bytes stand" \
  'said "^refused stale:" && [ "$(git -C "$N" rev-parse HEAD)" = "$h2" ] && [ "$(committed_sha)" = "$(sha "$V3")" ] && cmp -s "$N/site/nodes.json" "$V3"'
nf_run "$V1" "$(sha "$V3")"
check "read again, it commits on top" 'said "^done committed" && [ "$(git -C "$N" rev-parse HEAD~1)" = "$h2" ] && [ "$(committed_sha)" = "$(sha "$V1")" ]'

# A pin update (image-update's commit) lands between the base read and the
# write: it is another file, so the base still holds, and the pin stays.
printf '%s\n' '{"images":{"pg":{"tag":"17.2"}}}' >"$N/site/images.lock.json"
git -C "$N" commit -qm "images: pg 17.2" -- site/images.lock.json
nf_run "$V2" "$(sha "$V1")"
check "a pin update in between: the policy commits, the pin stays" \
  'said "^done committed" && [ "$(git -C "$N" show HEAD:site/images.lock.json | jq -r .images.pg.tag)" = 17.2 ] && [ "$(git -C "$N" log -2 --format=%s | tail -1)" = "images: pg 17.2" ]'

# An Apply between two policy edits: it never writes nodes.json (the
# adapter's list has no such name, apply_run.rs), so it commits apps.json
# alone, through the commit step, and the newer revision survives.
AN="$T/applynodes"
mkdir -p "$AN"
printf '%s' '{"files":{"apps.json":"{\"schemaVersion\":2,\"apps\":{\"iris\":{\"stage\":\"lab\"}}}\n"}}' >"$AN/payload"
nstep() {
  VERBS_DIR="$AN" PREV_DIR="$NP" FLAKE="$N" SITE_DIR="$N/site" ENGINE_CLONE="$T/none" PAYLOAD="$AN/payload" \
    REQ_ID=an1 STARTED_AT=now bash "$T/apply-run.sh" --step <<<"$1" 2>>"$T/apply-core.out"
}
newest="$(committed_sha)"
h3="$(git -C "$N" rev-parse HEAD)"
nstep '{"step":"backup","name":"apps.json"}' >/dev/null
nstep '{"step":"put","name":"apps.json"}' >/dev/null
nstep '{"step":"stage","names":["apps.json"]}' >/dev/null
sha_reply="$(nstep '{"step":"commit","subject":"apps: iris: lab","actor":"test","names":["apps.json"],"trailer":"Daedalus-Operation: 00000000000000aa"}')"
check "the commit step answers the short hash" \
  '[ "$(jq -r .value <<<"$sha_reply")" = "$(git -C "$N" rev-parse --short HEAD)" ]'
check "the newer policy revision survives; the Apply's commit holds apps.json alone" \
  '[ "$(committed_sha)" = "$newest" ] && cmp -s "$N/site/nodes.json" "$V2" && [ "$(git -C "$N" diff --name-only "$h3" HEAD)" = site/apps.json ] && [ "$(git -C "$N" log -1 --format=%s)" = "apps: iris: lab" ] && git -C "$N" log -1 --format=%B | grep -qx "Daedalus-Operation: 00000000000000aa"'
# And the policy edit that comes after it still has its base.
ha="$(git -C "$N" rev-parse HEAD)"
nf_run "$V4" "$newest"
check "the next policy edit commits on top of the Apply" 'said "^done committed" && [ "$(git -C "$N" rev-parse HEAD~1)" = "$ha" ] && [ "$(committed_sha)" = "$(sha "$V4")" ]'

# An interrupted write: killed between writing the file and committing it.
# The same bytes asked again are finished; other bytes put the old back.
cp "$N/site/nodes.json" "$NP/nodes.json"
rm -f "$NP/nodes.json.absent"
cp "$V3" "$N/site/nodes.json"
printf '%s' "$(sha "$V3")" >"$NP/nodes-file.pending"
h4="$(git -C "$N" rev-parse HEAD)"
nf_run "$V3" "$(sha "$V4")"
check "an interrupted write of the same bytes is finished, the marker gone" \
  'said "^done committed" && [ "$(committed_sha)" = "$(sha "$V3")" ] && [ ! -e "$NP/nodes-file.pending" ] && git -C "$N" diff --quiet HEAD -- site'
cp "$N/site/nodes.json" "$NP/nodes.json"
cp "$V1" "$N/site/nodes.json"
printf '%s' "$(sha "$V1")" >"$NP/nodes-file.pending"
nf_run "$V2" "$(sha "$V3")"
check "an interrupted write of other bytes is put back, then these are committed" \
  'said "^done committed" && grep -q "putting back" "$T/nf.out" && [ "$(committed_sha)" = "$(sha "$V2")" ] && [ ! -e "$NP/nodes-file.pending" ]'

# What is not the verb's own is refused, and left as it was.
h5="$(git -C "$N" rev-parse HEAD)"
refused_as() {
  said "^refused $1" && [ "$(git -C "$N" rev-parse HEAD)" = "$h5" ]
}
cp "$V1" "$N/site/nodes.json"
nf_run "$V3" "$(sha "$V2")"
check "a hand edit of nodes.json is refused and kept" 'refused_as "site/nodes.json has changes no writer committed" && cmp -s "$N/site/nodes.json" "$V1"'
git -C "$N" checkout -q -- site/nodes.json
echo '{"apps":"hand"}' >"$N/site/apps.json"
nf_run "$V3" "$(sha "$V2")"
check "an unexpected dirty path under site/ is refused, nothing written" \
  'refused_as "unexpected changes under site/ (site/apps.json)" && cmp -s "$N/site/nodes.json" "$V2" && [ "$(cat "$N/site/apps.json")" = "{\"apps\":\"hand\"}" ]'
git -C "$N" add site/apps.json
nf_run "$V3" "$(sha "$V2")"
check "staged, too" 'refused_as "unexpected changes under site/"'
git -C "$N" reset -q -- site/apps.json
git -C "$N" checkout -q -- site/apps.json
: >"$N/.git/index.lock"
nf_run "$V3" "$(sha "$V2")"
check "a git operation in progress is refused" 'refused_as "a git operation is in progress"'
rm -f "$N/.git/index.lock"
jq -n --rawfile f "$V3" --arg b "$(sha "$V2")" \
  '{id: "n2", verb: "nodes-file", selectors: {}, payload: ({actor: "test", base: $b, sha256: ("0" * 64), file: $f} | tojson)}' >"$N/creds/request"
: >"$LOGGED"
CREDENTIALS_DIRECTORY="$N/creds" bash "$T/nodes-file.sh" >"$T/nf.out" 2>&1
check "bytes that are not their digest are refused" 'grep -q "^DAEDALUS_DETAIL=the file is not the digest" "$LOGGED" && [ "$(git -C "$N" rev-parse HEAD)" = "$h5" ]'
nf_run "$V3" "$(sha "$V2")"
check "with the tree clean again, it commits" 'said "^done committed" && git -C "$N" diff --quiet HEAD -- site'
check "every nodes commit holds site/nodes.json alone" \
  '[ -z "$(git -C "$N" log --format=%H --grep="^nodes: " | while read -r c; do git -C "$N" diff-tree --no-commit-id --name-only -r "$c"; done | grep -vx site/nodes.json)" ]'

# The feed reader's grant (host/feeds-grant.sh), the real script with
# stubbed signing and HTTP: what it publishes, what it refuses and revokes.
# GitHub answers by scenario; `trace` records each call, DELETEs by the
# token they carry.
echo "# feeds-grant"
fg_case() (
  local scenario="$1"
  local run="$T/fg-$scenario"
  rm -rf -- "$run"
  mkdir -p "$run/tmp" "$run/out"
  : >"$run/trace"
  : >"$run/pem"
  if [ -n "${2-}" ]; then
    printf '%s' "$2" >"$run/out/feeds.json"
    chmod 0400 "$run/out/feeds.json"
  fi
  cat >"$run/stubs.sh" <<EOF
RUN='$run'
SCENARIO='$scenario'
EOF
  cat >>"$run/stubs.sh" <<'EOF'
gh_jwt() { printf 'mock.jwt.signature'; }
gh_api() {
  local who=app
  grep -q 'Bearer probe-secret' "$3" && who=probe
  grep -q 'Bearer grant-secret' "$3" && who=grant
  grep -q 'Bearer old-secret' "$3" && who=old
  printf '%s:%s:%s\n' "$1" "$2" "$who" >>"$RUN/trace"
  GH_STATUS=200
  case "$1 $2 $who" in
  'GET /app/installations?per_page=100 app')
    jq -n --arg s "$SCENARIO" '[{id:99, account:{login:"Example",id:12}, permissions:{metadata:"read",contents:"read",checks:"write"}}]
      | if $s=="suspended" then .[0].suspended_at="today" else . end' >"$GH_TMP/body"
    ;;
  'POST /app/installations/99/access_tokens app')
    GH_STATUS=201
    if jq -e '. == {permissions:{metadata:"read"}}' "$4" >/dev/null; then
      jq -n '{token:"probe-secret",expires_at:(now+3600|todateiso8601),permissions:{metadata:"read"}}' >"$GH_TMP/body"
      return 0
    fi
    jq -e '. == {repository_ids:[45],permissions:{contents:"read",metadata:"read"}}' "$4" >/dev/null || return 1
    if [ "$SCENARIO" = outage ]; then GH_STATUS=502; echo '{"message":"bad gateway"}' >"$GH_TMP/body"; return 0; fi
    jq --arg s "$SCENARIO" '{token:"grant-secret",expires_at:(now+3600|todateiso8601),permissions,
        repository_selection:"selected",repositories:[{id:45,private:false}]}
      | if $s=="write" then .permissions.checks="write"
        elif $s=="private" then .repositories[0].private=true
        elif $s=="short" then .expires_at=(now+60|todateiso8601) else . end' "$4" >"$GH_TMP/body"
    ;;
  'GET /installation/repositories?per_page=100 probe')
    jq -n --arg s "$SCENARIO" '{total_count:3,repositories:[
        {id:40,private:true,owner:{id:12}},{id:50,private:false,owner:{id:12}},
        {id:45,private:false,owner:{id:12}},{id:41,private:false,owner:{id:13}}]}
      | if $s=="no-public" then .repositories |= map(.private=true) else . end' >"$GH_TMP/body"
    ;;
  'GET /installation/repositories?per_page=2 grant')
    jq -n --arg s "$SCENARIO" '{total_count:1,repositories:[{id:45,private:false,owner:{id:12}}]}
      | if $s=="reach" then .total_count=2 else . end' >"$GH_TMP/body"
    ;;
  'DELETE /installation/token '*) GH_STATUS=204 ;;
  *) return 1 ;;
  esac
}
EOF
  agent "$run/fg.sh" "$(printf 'PEM=%q\nCLIENT_ID=c\nOWNER=Example\nOWNER_ID=12\nOUT_DIR=%q\nREADER_UID=%q' \
    "$run/pem" "$run/out" "$(id -u)")" github-lib.sh
  cat "$run/stubs.sh" "$HOST/feeds-grant.sh" >>"$run/fg.sh"
  local rc=0
  TMPDIR="$run/tmp" bash "$run/fg.sh" >"$run/log" 2>&1 || rc=$?
  echo "$rc" >"$run/rc"
)
fg_trace() { tr '\n' ' ' <"$T/fg-$1/trace" | sed 's/ $//'; }
fg_file() { jq -e "$2" "$T/fg-$1/out/feeds.json" >/dev/null 2>&1; }
# Nothing secret in a log, nothing left in the temp dir, no stray file.
fg_clean() {
  ! grep -Eq 'secret|mock.jwt' "$T/fg-$1/log" && [ -z "$(ls -A "$T/fg-$1/tmp")" ] &&
    [ "$(ls -A "$T/fg-$1/out")" = feeds.json ] && [ "$(stat -c %a "$T/fg-$1/out/feeds.json")" = 400 ]
}
LIST='GET:/app/installations?per_page=100:app POST:/app/installations/99/access_tokens:app GET:/installation/repositories?per_page=100:probe DELETE:/installation/token:probe POST:/app/installations/99/access_tokens:app'

fg_case ok
check "feeds-grant publishes a read-only grant on the lowest public repository" \
  '[ "$(fg_trace ok)" = "$LIST GET:/installation/repositories?per_page=2:grant" ] && fg_clean ok &&
   fg_file ok ".state==\"ok\" and .token==\"grant-secret\" and .repository=={id:45,private:false}
     and .permissions=={contents:\"read\",metadata:\"read\"} and .expiresAt>now and .generation>0 and .installation==99" &&
   [ "$(cat "$T/fg-ok/rc")" = 0 ] && [ "$(stat -c %u "$T/fg-ok/out/feeds.json")" = "$(id -u)" ]'

for scenario in write private short; do
  fg_case "$scenario"
  check "feeds-grant revokes and refuses a $scenario grant" \
    '[ "$(fg_trace "$scenario")" = "$LIST DELETE:/installation/token:grant" ] && fg_clean "$scenario" &&
     fg_file "$scenario" ".state==\"refused\" and (has(\"token\")|not)" && [ "$(cat "$T/fg-$scenario/rc")" = 0 ]'
done
fg_case reach
check "feeds-grant refuses a grant that reaches more than its repository" \
  '[ "$(fg_trace reach)" = "$LIST GET:/installation/repositories?per_page=2:grant DELETE:/installation/token:grant" ] &&
   fg_clean reach && fg_file reach ".state==\"refused\" and (.reason|test(\"more than one\")) and (has(\"token\")|not)"'
fg_case no-public
check "feeds-grant mints nothing without a public repository to bind to" \
  '[ "$(fg_trace no-public)" = "GET:/app/installations?per_page=100:app POST:/app/installations/99/access_tokens:app GET:/installation/repositories?per_page=100:probe DELETE:/installation/token:probe" ] &&
   fg_clean no-public && fg_file no-public ".state==\"refused\" and (.reason|test(\"no public repository\"))"'

OLD_OK="$(jq -nc '{version:1,state:"ok",token:"old-secret",expiresAt:(now+3000|floor),generation:1,mintedAt:((now-1200)|todateiso8601)}')"
OLD_SHORT="$(jq -nc '{version:1,state:"ok",token:"old-secret",expiresAt:(now+120|floor),generation:1,mintedAt:((now-3480)|todateiso8601)}')"
fg_case ok "$OLD_OK"
mv "$T/fg-ok" "$T/fg-rotate"
check "feeds-grant revokes the previous grant once the next is published" \
  '[ "$(fg_trace rotate)" = "$LIST GET:/installation/repositories?per_page=2:grant DELETE:/installation/token:old" ] &&
   fg_clean rotate && fg_file rotate ".token==\"grant-secret\""'
fg_case suspended "$OLD_OK"
check "feeds-grant revokes the grant of a suspended installation" \
  '[ "$(fg_trace suspended)" = "GET:/app/installations?per_page=100:app DELETE:/installation/token:old" ] &&
   fg_clean suspended && fg_file suspended ".state==\"not-installed\" and (has(\"token\")|not)"'
fg_case outage "$OLD_OK"
check "an outage keeps a grant with time left, and records why" \
  'fg_clean outage && fg_file outage ".state==\"ok\" and .token==\"old-secret\" and (.lastError.reason|test(\"502\"))" &&
   ! grep -q "DELETE:/installation/token:old" "$T/fg-outage/trace"'
mv "$T/fg-outage" "$T/fg-outage-kept"
fg_case outage "$OLD_SHORT"
check "an outage with no time left publishes the error, the old token revoked" \
  'fg_clean outage && fg_file outage ".state==\"error\" and (has(\"token\")|not)" && grep -q "DELETE:/installation/token:old" "$T/fg-outage/trace"'
THROTTLED="$(jq -nc '{version:1,state:"ok",token:"old-secret",expiresAt:(now+3000|floor),generation:1,mintedAt:(now|todateiso8601)}')"
fg_case throttled "$THROTTLED"
check "feeds-grant asks GitHub at most once a minute" \
  '[ -z "$(fg_trace throttled)" ] && fg_file throttled ".token==\"old-secret\"" && [ "$(cat "$T/fg-throttled/rc")" = 0 ]'

# The deploy reader's grants (host/deploy-grant.sh), the real script with
# stubbed signing and HTTP: one read-only grant per installation, the
# installation facts without their tokens, and what it refuses and revokes.
echo "# deploy-grant"
dg_case() (
  local scenario="$1"
  local run="$T/dg-$scenario"
  rm -rf -- "$run"
  mkdir -p "$run/tmp" "$run/out" "$run/tokens"
  : >"$run/trace"
  : >"$run/pem"
  jq -n '{version:1,state:"ok",installationId:99,account:{login:"Example",id:12},repositorySelection:"all",
          token:"primary-secret",expiresAt:"2030-01-01T00:00:00Z",mintedAt:"2029-12-31T23:00:00Z"}' >"$run/tokens/installation.json"
  jq -n '{version:1,installations:[{state:"ok",installationId:77,account:{login:"Other",id:13},repositorySelection:"selected",
          token:"other-primary-secret",expiresAt:"2030-01-01T00:00:00Z",mintedAt:"2029-12-31T23:00:00Z"}]}' >"$run/tokens/installations.json"
  if [ -n "${2-}" ]; then
    printf '%s' "$2" >"$run/out/github.json"
    chmod 0400 "$run/out/github.json"
  fi
  cat >"$run/stubs.sh" <<EOF
RUN='$run'
SCENARIO='$scenario'
EOF
  cat >>"$run/stubs.sh" <<'EOF'
gh_jwt() { printf 'mock.jwt.signature'; }
gh_api() {
  local who=app
  grep -q 'Bearer grant99-secret' "$3" && who=g99
  grep -q 'Bearer grant77-secret' "$3" && who=g77
  grep -q 'Bearer old-secret' "$3" && who=old
  printf '%s:%s:%s\n' "$1" "$2" "$who" >>"$RUN/trace"
  GH_STATUS=200
  case "$1 $2 $who" in
  'GET /app/installations?per_page=100 app')
    jq -n '[{id:99, account:{login:"Example",id:12}, repository_selection:"all",
             permissions:{metadata:"read",contents:"write",pages:"write",deployments:"write",checks:"write"}},
            {id:77, account:{login:"Other",id:13}, repository_selection:"selected",
             permissions:{metadata:"read",contents:"read"}}]' >"$GH_TMP/body"
    ;;
  'POST /app/installations/99/access_tokens app')
    GH_STATUS=201
    jq -e '. == {permissions:{metadata:"read",contents:"read",pages:"read",deployments:"read"}}' "$4" >/dev/null || return 1
    jq --arg s "$SCENARIO" '{token:"grant99-secret",expires_at:(now+3600|todateiso8601),permissions,repository_selection:"all"}
      | if $s=="write" then .permissions.checks="write"
        elif $s=="selection" then .repository_selection="selected" else . end' "$4" >"$GH_TMP/body"
    ;;
  'POST /app/installations/77/access_tokens app')
    GH_STATUS=201
    jq -e '. == {permissions:{metadata:"read",contents:"read"}}' "$4" >/dev/null || return 1
    jq '{token:"grant77-secret",expires_at:(now+3600|todateiso8601),permissions,repository_selection:"selected"}' "$4" >"$GH_TMP/body"
    ;;
  'DELETE /installation/token '*) GH_STATUS=204 ;;
  *) return 1 ;;
  esac
}
EOF
  agent "$run/dg.sh" "$(printf 'PEM=%q\nCLIENT_ID=c\nOWNER=Example\nOWNER_ID=12\nTOKEN_DIR=%q\nOUT_DIR=%q\nREADER_UID=%q' \
    "$run/pem" "$run/tokens" "$run/out" "$(id -u)")" github-lib.sh
  cat "$run/stubs.sh" "$HOST/deploy-grant.sh" >>"$run/dg.sh"
  local rc=0
  TMPDIR="$run/tmp" bash "$run/dg.sh" >"$run/log" 2>&1 || rc=$?
  echo "$rc" >"$run/rc"
)
dg_trace() { tr '\n' ' ' <"$T/dg-$1/trace" | sed 's/ $//'; }
dg_file() { jq -e "$2" "$T/dg-$1/out/github.json" >/dev/null 2>&1; }
# Nothing secret in a log, no primary token in the file, nothing left in the
# temp dir, no stray file.
dg_clean() {
  ! grep -Eq 'secret|mock.jwt' "$T/dg-$1/log" && ! grep -q 'primary-secret' "$T/dg-$1/out/github.json" &&
    [ -z "$(ls -A "$T/dg-$1/tmp")" ] && [ "$(ls -A "$T/dg-$1/out")" = github.json ] &&
    [ "$(stat -c %a "$T/dg-$1/out/github.json")" = 400 ]
}
DG_MINT='GET:/app/installations?per_page=100:app POST:/app/installations/99/access_tokens:app GET:/app/installations?per_page=100:app POST:/app/installations/77/access_tokens:app'

dg_case ok
check "deploy-grant publishes one read-only grant per installation and the facts without tokens" \
  '[ "$(dg_trace ok)" = "$DG_MINT" ] && dg_clean ok && [ "$(cat "$T/dg-ok/rc")" = 0 ] &&
   dg_file ok ".version==2 and .generation>0 and (.grants|length)==2
     and (.grants[0]|.installation==99 and .owner==true and .token==\"grant99-secret\" and .expiresAt>now
          and .permissions=={metadata:\"read\",contents:\"read\",pages:\"read\",deployments:\"read\"})
     and (.grants[1]|.installation==77 and .owner==false and .token==\"grant77-secret\"
          and .permissions=={metadata:\"read\",contents:\"read\"})
     and .owner.document.hasToken==true and (.owner.document|has(\"token\")|not)
     and .owner.document.installationId==99 and .owner.mtimeMs>0
     and .others.document.installations[0].hasToken==true
     and (.others.document.installations[0]|has(\"token\")|not) and .refused==[]"'

for scenario in write selection; do
  dg_case "$scenario"
  check "deploy-grant revokes and refuses a $scenario grant, keeping the other installation's" \
    '[ "$(dg_trace "$scenario")" = "GET:/app/installations?per_page=100:app POST:/app/installations/99/access_tokens:app DELETE:/installation/token:g99 GET:/app/installations?per_page=100:app POST:/app/installations/77/access_tokens:app" ] &&
     dg_clean "$scenario" && dg_file "$scenario" "(.grants|map(.installation))==[77] and .refused[0].account==\"Example\""'
done

DG_OLD="$(jq -nc '{version:2,generation:1,mintedAt:((now-1200)|todateiso8601),grants:[{account:"Example",installation:99,owner:true,token:"old-secret",expiresAt:(now+3000|floor),permissions:{metadata:"read"}}]}')"
dg_case ok "$DG_OLD"
mv "$T/dg-ok" "$T/dg-rotate"
check "deploy-grant revokes the previous grants once the next are published" \
  '[ "$(dg_trace rotate)" = "$DG_MINT DELETE:/installation/token:old" ] && dg_clean rotate && dg_file rotate ".grants[0].token==\"grant99-secret\""'
DG_RECENT="$(jq -nc '{version:2,generation:1,mintedAt:(now|todateiso8601),grants:[{account:"Example",installation:99,owner:true,token:"old-secret",expiresAt:(now+3000|floor),permissions:{metadata:"read"}}]}')"
dg_case throttled "$DG_RECENT"
check "deploy-grant asks GitHub at most once a minute, the facts republished" \
  '[ -z "$(dg_trace throttled)" ] && dg_clean throttled && [ "$(cat "$T/dg-throttled/rc")" = 0 ] &&
   dg_file throttled ".grants[0].token==\"old-secret\" and .owner.document.installationId==99"'

# Accounts are told apart by GitHub's number (host/github-token.sh,
# host/runner-github.sh, host/deploy-grant.sh). Here the owner and the trusted
# account were both renamed since the configuration was written, and a stranger
# took the trusted account's old name.
echo "# accounts by number"
cat >"$T/accounts-stubs.sh" <<'EOF'
gh_jwt() { printf 'mock.jwt.signature'; }
gh_api() {
  printf '%s %s\n' "$1" "$2" >>"$TRACE"
  GH_STATUS=200
  case "$1 $2" in
  'GET /app/installations?per_page=100')
    jq -n '{metadata:"read",contents:"read",actions:"read",administration:"write"} as $p | [
      {id:99, account:{login:"New-Owner",id:12}, repository_selection:"all", permissions:$p},
      {id:77, account:{login:"new-name",id:13}, repository_selection:"all", permissions:$p},
      {id:66, account:{login:"old-name",id:14}, repository_selection:"all", permissions:$p}]' >"$GH_TMP/body"
    ;;
  'POST /app/installations/'*'/access_tokens')
    [ "${MINT:-ok}" = ok ] || { GH_STATUS=502; echo '{"message":"bad gateway"}' >"$GH_TMP/body"; return 0; }
    GH_STATUS=201
    jq '{token:"mock-secret",expires_at:(now+3600|todateiso8601),permissions,repository_selection:"all"}' "$4" >"$GH_TMP/body"
    ;;
  'GET /repos/'*'/actions/runs/'*)
    jq -n --argjson id "${RUN_OWNER:-13}" '{event:"push",repository:{id:5,owner:{id:$id}},head_repository:{id:5}}' >"$GH_TMP/body"
    ;;
  'POST /repos/'*'/actions/runners/generate-jitconfig')
    GH_STATUS=201
    echo '{"encoded_jit_config":"mock-config","runner":{"id":3}}' >"$GH_TMP/body"
    ;;
  'DELETE '*) GH_STATUS=204 ;;
  *) return 1 ;;
  esac
}
EOF
# $1 the case's directory, $2 the script, then lines of its own.
accounts_agent() {
  local run="$1" script="$2"
  shift 2
  rm -rf -- "$run"
  mkdir -p "$run/tmp" "$run/out" "$run/tokens" "$run/creds"
  : >"$run/trace"
  : >"$run/pem"
  agent "$run/run.sh" "$(printf 'PEM=%q\nCLIENT_ID=c\nOWNER=old-owner\nOWNER_ID=12\nTRUSTED_ACCOUNT_IDS=(13)\nOUT_DIR=%q\nTRACE=%q\n' \
    "$run/pem" "$run/out" "$run/trace"
    printf '%s\n' "$@")" lib.sh github-lib.sh
  cat "$T/accounts-stubs.sh" "$HOST/$script" >>"$run/run.sh"
}
accounts_run() {
  local rc=0
  CREDENTIALS_DIRECTORY="$1/creds" TMPDIR="$1/tmp" bash "$1/run.sh" >"$1/log" 2>&1 || rc=$?
  echo "$rc" >"$1/rc"
}

accounts_agent "$T/names-token" github-token.sh
accounts_run "$T/names-token"
check "github-token: the owner and a trusted account keep their tokens under their new names" \
  'jq -e ".state==\"ok\" and .account=={login:\"New-Owner\",id:12} and .installationId==99" "$T/names-token/out/installation.json" >/dev/null &&
   jq -e ".installations[0]|.state==\"ok\" and .account=={login:\"new-name\",id:13} and (.token|type)==\"string\"" "$T/names-token/out/installations.json" >/dev/null'
check "github-token: a stranger under a trusted account's old name gets no token" \
  'jq -e ".installations[1]|.state==\"untrusted\" and .account.id==14 and .token==null" "$T/names-token/out/installations.json" >/dev/null &&
   ! grep -q "installations/66/" "$T/names-token/trace"'

# $1 the case, $2 the payload, then lines of the script's own.
runner_case() {
  local run="$T/names-$1" payload="$2"
  shift 2
  accounts_agent "$run" runner-github.sh "$@"
  jq -n --arg p "$payload" '{id:"run1",verb:"runner-github",payload:$p}' >"$run/creds/request"
  accounts_run "$run"
}
runner_ask() {
  jq -nc --argjson owner "$1" '{op:"jit",owner:$owner,repo:"demo",run:8,name:"mac-1",labels:["self-hosted"]}'
}
runner_case renamed "$(runner_ask 13)"
check "runner-github: a renamed account's runner is registered under its new name" \
  'grep -qx "POST /repos/new-name/demo/actions/runners/generate-jitconfig" "$T/names-renamed/trace" &&
   grep -qx "DELETE /installation/token" "$T/names-renamed/trace" &&
   jq -e ".runnerId==3" "$T/names-renamed/out/run1.json" >/dev/null && ! grep -Eq "mock-(secret|config)" "$T/names-renamed/log"'
runner_case owner "$(runner_ask 12)" RUN_OWNER=12
check "runner-github: so is the owner's" \
  'grep -qx "POST /repos/New-Owner/demo/actions/runners/generate-jitconfig" "$T/names-owner/trace"'
runner_case stranger "$(runner_ask 14)"
check "runner-github: a stranger under the old name is refused before GitHub is asked" \
  '[ ! -s "$T/names-stranger/trace" ] && grep -q "not the App.s owner nor an account" "$T/names-stranger/log" && [ -z "$(ls -A "$T/names-stranger/out")" ]'
runner_case byname "$(runner_ask '"old-name"')"
check "runner-github: a name is not an account" \
  '[ ! -s "$T/names-byname/trace" ] && grep -q "names no account" "$T/names-byname/log"'
runner_case otherrun "$(runner_ask 13)" RUN_OWNER=14
check "runner-github: a run of another account's repository gets no runner" \
  '! grep -q generate-jitconfig "$T/names-otherrun/trace" && grep -qx "DELETE /installation/token" "$T/names-otherrun/trace" && [ -z "$(ls -A "$T/names-otherrun/out")" ]'
runner_case remove '{"op":"remove","owner":13,"repo":"demo","runner":3}'
check "runner-github: a renamed account's runner is removed under its new name" \
  'grep -qx "DELETE /repos/new-name/demo/actions/runners/3" "$T/names-remove/trace"'

# The run reader finds a token by the account's number, so its copy holds it.
mkdir -p "$T/rt/in" "$T/rt/out"
echo '{"state":"ok","installationId":5,"account":{"login":"op","id":12},"token":"ghs_a"}' >"$T/rt/in/installation.json"
echo '{"version":1,"installations":[{"state":"ok","installationId":6,"account":{"login":"friend","id":34},"token":"ghs_b"}]}' >"$T/rt/in/installations.json"
HOST="$HOST" TOKEN_DIR="$T/rt/in" OUT_DIR="$T/rt/out" READER_UID="$(id -u)" bash -c 'chown() { :; }; . "$HOST/runners-tokens.sh"'
check "runners-tokens copies state, number, name and token, nothing else" \
  '[ "$(jq -Sc . "$T/rt/out/installation.json" "$T/rt/out/installations.json" | tr -d "\n")" = "{\"account\":{\"id\":12,\"login\":\"op\"},\"state\":\"ok\",\"token\":\"ghs_a\"}{\"installations\":[{\"account\":{\"id\":34,\"login\":\"friend\"},\"state\":\"ok\",\"token\":\"ghs_b\"}]}" ]'

# The hourly files still say the old names; deploy-grant asks GitHub itself.
grant_case() {
  local run="$T/names-$1"
  shift
  accounts_agent "$run" deploy-grant.sh "$(printf 'TOKEN_DIR=%q\nREADER_UID=%q' "$run/tokens" "$(id -u)")" "$@"
  jq -n '{version:1,state:"ok",installationId:99,account:{login:"old-owner",id:12},mintedAt:"m"}' >"$run/tokens/installation.json"
  jq -n '{version:1,installations:[
    {state:"ok",installationId:77,account:{login:"old-name",id:13},mintedAt:"m"},
    {state:"untrusted",installationId:66,account:{login:"new-name",id:14},mintedAt:"m"}]}' >"$run/tokens/installations.json"
  jq -n '{version:2,generation:1,mintedAt:((now-1200)|todateiso8601),grants:[
    {account:"new-name",accountId:14,installation:66,owner:false,token:"stranger-secret",expiresAt:(now+3000|floor),permissions:{metadata:"read"}},
    {account:"old-name",accountId:13,installation:77,owner:false,token:"kept-secret",expiresAt:(now+3000|floor),permissions:{metadata:"read"}}]}' >"$run/out/github.json"
  chmod 0400 "$run/out/github.json"
  accounts_run "$run"
}
grant_case grants
check "deploy-grant: renamed accounts are granted under their new names, a stranger is not" \
  'jq -e "[.grants[]|[.account,.accountId]]==[[\"New-Owner\",12],[\"new-name\",13]]" "$T/names-grants/out/github.json" >/dev/null &&
   ! grep -q "installations/66/" "$T/names-grants/trace"'
grant_case kept MINT=down
check "deploy-grant: an outage keeps the renamed account's own last grant, never its namesake's" \
  'jq -e "[.grants[]|[.account,.accountId,.token]]==[[\"new-name\",13,\"kept-secret\"]]" "$T/names-kept/out/github.json" >/dev/null'

# ── 16. the controller's Apply: its trailer, and its reconcile ─────────────
# Wave 6.5.4 (agent controller/api/apply.rs): every Apply is an operation the
# controller planned. Its base and its id are the adapter's to check
# (apply_run.rs); the commit step writes the operation as a trailer, and
# apply-reconcile finds it again by that alone.
echo "# apply: the controller's operation"
stub daedalus-agent <<'EOF'
[ "$1" = outcome ] || exit 2
printf '%s %s\n' "$2" "$3" >>"$LOGGED"
printf '%s\n' "$3"
EOF
: >"$LOGGED"
O="$T/opconf"
mkdir -p "$O/site" "$T/opprev" "$T/op"
git init -q "$O"
echo '{"a":1}' >"$O/site/site.json"
git -C "$O" add -A
git -C "$O" commit -qm init
op_head="$(git -C "$O" rev-parse HEAD)"
agent "$T/reconcile.sh" 'set -euo pipefail' lib.sh site-lib.sh apply-reconcile.sh
printf '%s' '{"files":{"site.json":"{\"a\":2}\n"}}' >"$T/op/payload"
ostep() {
  VERBS_DIR="$T/op" PREV_DIR="$T/opprev" FLAKE="$O" SITE_DIR="$O/site" ENGINE_CLONE="$T/none" PAYLOAD="$T/op/payload" \
    REQ_ID=op2 STARTED_AT=now bash "$T/apply-run.sh" --step <<<"$1" 2>>"$T/apply-op.out"
}
# $1 the operation, $2 the base's head; the last word lands in $LOGGED.
op_reconcile() {
  mkdir -p "$T/rec/creds"
  jq -n --arg op "$1" --arg head "$2" \
    '{id: "rec1", verb: "apply-reconcile", selectors: {}, payload: ({operation: $op, base: {head: $head, files: {}}} | tojson)}' \
    >"$T/rec/creds/request"
  : >"$LOGGED"
  CREDENTIALS_DIRECTORY="$T/rec/creds" PREV_DIR="$T/opprev" SITE_DIR="$O/site" LOCKFILE="$T/rebuild.lock" \
    SITE_LOCK="$T/site.lock" bash "$T/reconcile.sh" >"$T/reconcile.out" 2>&1
}
OP1=0123456789abcdef
op_reconcile "$OP1" "$op_head"
check "an operation that wrote nothing reconciles absent" 'grep -qx "done absent" "$LOGGED"'
OP2=fedcba9876543210
ostep '{"step":"backup","name":"site.json"}' >/dev/null
ostep '{"step":"put","name":"site.json"}' >/dev/null
ostep '{"step":"stage","names":["site.json"]}' >/dev/null
ostep "$(jq -nc --arg t "Daedalus-Operation: $OP2" '{step: "commit", subject: "site: timezone", actor: "test", names: ["site.json"], trailer: $t}')" >/dev/null
check "the commit carries the operation's trailer" \
  'git -C "$O" log -1 --format=%B | grep -qx "Daedalus-Operation: $OP2" && [ "$(cat "$O/site/site.json")" = "{\"a\":2}" ]'
op_commit="$(git -C "$O" rev-parse HEAD)"
op_reconcile "$OP2" "$op_head"
check "reconcile finds the commit by its trailer; no generation built from it runs here" \
  'grep -qx "done committed $op_commit unbuilt" "$LOGGED"'
op_reconcile "$OP2" "$op_commit"
check "a commit before the base is not the operation's" 'grep -qx "done absent" "$LOGGED"'
echo '{"a":1}' >"$O/site/site.json"
git -C "$O" commit -qm "site: revert" -m "Daedalus-Operation: $OP2" -- site/site.json
op_reconcile "$OP2" "$op_head"
check "a commit and its rollback's reconcile absent" 'grep -qx "done absent" "$LOGGED"'
op_reconcile "not-an-op" "$op_head"
check "reconcile refuses a payload with no operation" 'grep -q "^refused the payload names no operation" "$LOGGED"'
printf '%s' '{"state":"failed","phase":"validating","outcome":"unchanged","note":"Nothing was changed.","error":"stale","commit":"","operation":"fedcba9876543210"}' |
  VERBS_DIR="$T/op" REQ_ID=op2 STARTED_AT=then bash "$T/apply-run.sh" --status
check "the status is written in the page's shape" \
  'jq -e "keys_unsorted == [\"id\",\"state\",\"phase\",\"outcome\",\"note\",\"error\",\"startedAt\",\"finishedAt\",\"commit\",\"operation\"] and .id == \"op2\" and .startedAt == \"then\"" "$T/op/apply-status.json" >/dev/null'

# ── 16. the image labels: two podman calls, whatever the box runs ──────────
# A label set, a language image's own version, and an image gone from the
# store under its running container (`inspect` then exits 125 and prints the
# others).
echo "# image-snapshot"
stub podman <<'EOF'
echo "$1" >>"$PODMAN_CALLS"
case "$1" in
ps)
  echo '[{"State":"running","StartedAt":9,"Names":["web"],"Image":"ghcr.io/x/web:latest@sha256:ab","ImageID":"i1"},
    {"State":"running","Names":["job"],"Image":"localhost:5000/python:3.13-alpine","ImageID":"i2"},
    {"State":"running","Names":["twin"],"Image":"localhost:5000/python:3.13-alpine","ImageID":"i2"},
    {"State":"running","Names":["gone"],"Image":"docker.io/y/gone:1","ImageID":"i3"},
    {"State":"exited","StartedAt":-5,"Names":["old"],"Image":"docker.io/y/old:1@sha256:ab","ImageID":"i4"}]'
  ;;
image)
  echo '[{"Id":"i1","Labels":{"org.opencontainers.image.version":"1.2","org.opencontainers.image.source":"s"},"Config":{"Env":["PATH=/bin"]}},
    {"Id":"i2","Labels":null,"Config":{"Env":["PYTHON_PIP_VERSION=9","PYTHON_VERSION=3.13.11"]}}]'
  exit 125
  ;;
esac
EOF
mkdir -p "$T/images"
agent "$T/image-snapshot.sh" 'set -euo pipefail' lib.sh image-snapshot.sh
PODMAN_CALLS="$T/podman.calls" PODMAN="$T/bin/podman" JQ="$(command -v jq)" OUT_DIR="$T/images" \
  APPS_USER="$OPERATOR_USER" APPS_GROUP="$OPERATOR_GROUP" APPS_HOME="$HOME" APPS_RUNTIME_DIR="$T" \
  bash "$T/image-snapshot.sh" >"$T/images.out" 2>&1 || true
check "every container's image is published, one gone from the store as unknown" \
  'jq -e ".web == {version: \"1.2\", revision: null, source: \"s\", created: null, configVersion: null}
    and .job.configVersion == \"3.13.11\" and .twin == .job and .job.version == null
    and (.gone | length == 5 and all(.[]; . == null)) and length == 4" "$T/images/labels.json" >/dev/null'
check "a container that does not run is listed beside them, without a label" \
  'jq -e "length == 5 and .[4] == {name: \"old\", image: \"docker.io/y/old:1\", state: \"exited\", startedAt: null}
    and .[0].startedAt == 9" "$T/images/containers.json" >/dev/null'
check "podman is asked twice" '[ "$(cat "$T/podman.calls")" = "$(printf "ps\nimage")" ]'

# ── 17. a dataset's newest snapshot, whatever order they are listed in ─────
echo "# system-snapshot"
stub zfs <<'EOF'
case "$*" in
*"-t snapshot"*) printf 'tank/state@b\t1700000900\ntank/state@a\t1700000100\ntank/media@x\t90\n' ;;
*) printf 'tank/state\t10\t2\t8\t90\tlegacy\ntank/none\t1\t0\t1\t90\tnone\n' ;;
esac
EOF
sed -n '/^datasets_json() {/,/^}/p' "$HOST/system-snapshot.sh" >"$T/datasets.sh"
# shellcheck source=/dev/null
(. "$T/datasets.sh" && ZFS="$T/bin/zfs" AWK="$(command -v awk)" JQ="$(command -v jq)" datasets_json) >"$T/datasets.json"
check "each dataset says how many snapshots it has and when the newest was taken" \
  'jq -e "map([.name, .snapshots, .latestAt]) == [[\"tank/state\", 2, 1700000900], [\"tank/none\", 0, null]]" "$T/datasets.json" >/dev/null'

# ── 18. two generations of a machine without ZFS switch live ──────────────
echo "# switch-guard"
for g in one two; do
  mkdir -p "$T/gen/$g" "$T/gen/$g-path/bin"
  touch "$T/gen/$g/nixos-version"
  ln -s "$T/gen/$g-path" "$T/gen/$g/sw"
  for part in kernel initrd kernel-modules; do ln -s "$T/$part" "$T/gen/$g/$part"; done
  ln -s /nix/store/x-systemd-262.2 "$T/gen/$g/systemd"
done
guard() { bash "$NIX/platform/upgrade-guard/switch-guard.sh" "$T/gen/two" "$T/gen/one"; }
check "other packages alone need no restart" "guard >/dev/null"
ln -s "$T/x-zfs-user-2.3.7/bin/zfs" "$T/gen/two-path/bin/zfs"
mkdir -p "$T/x-zfs-user-2.3.7/bin" && touch "$T/x-zfs-user-2.3.7/bin/zfs"
check "ZFS that was not there does" "! guard >/dev/null"

# ── 19. tools-update: the steps that write the list ───────────────────────
# The decisions are the machine's (agent/updates tools.rs, its tests);
# host/tools-run.sh acts, one effect per call.
echo "# tools-update: the steps"
L="$T/tools"
mkdir -p "$L/site" "$T/tools-verbs" "$T/tools-work"
git init -q "$L"
echo '{ }' >"$L/flake.nix"
git -C "$L" add -A
git -C "$L" commit -qm init
stub curl <<'EOF'
while [ "$#" -gt 1 ]; do
  case "$1" in -o) out="$2" ;; --max-filesize) most="$2" ;; esac
  shift
done
case "$1" in
https://maker.example/page) seq 60000 >"$out" ;;
https://maker.example/big) [ "$most" -ge 999 ] || exit 63 ;;
https://maker.example/*) echo x >"$out" ;;
*) exit 6 ;;
esac
EOF
stub gpg <<'EOF'
case "$*" in *--verify*) echo "[GNUPG:] VALIDSIG $SIGNED_BY 2026-01-01 $SIGNED_BY" ;; esac
EOF
agent "$T/tools-run.sh" "UPDATE_KIND=tools; quiet_begin() { :; }" lib.sh update-site.sh maintenance-run.sh tools-run.sh
tool_step() {
  VERBS_DIR="$T/tools-verbs" WORK="$T/tools-work" FLAKE="$L" SITE_DIR="$L/site" \
    bash "$T/tools-run.sh" --step <<<"$1" 2>>"$T/tools.out"
}
reply() { tool_step "$1" | jq -r .reply; }
check "a home without a list reads as empty" \
  '[ "$(tool_step "{\"effect\":\"read-tools-list\"}")" = "{\"reply\":\"text\",\"value\":\"\"}" ]'
check "a maker's page longer than an argument may be comes whole" \
  '[ "$(tool_step "{\"effect\":\"fetch-page\",\"url\":\"https://maker.example/page\",\"most\":9000000}" | jq -r .value | wc -l)" -ge 60000 ]'
check "a page too long, or no answer, is an error" \
  '[ "$(reply "{\"effect\":\"fetch-page\",\"url\":\"https://maker.example/big\",\"most\":9}")" = err ] && [ "$(reply "{\"effect\":\"fetch-page\",\"url\":\"https://nobody.example/\",\"most\":9}")" = err ]'
sig='{"effect":"check-signature","file":"https://maker.example/s","key":"https://maker.example/k","fingerprint":"AAAA"}'
export SIGNED_BY=AAAA
check "the maker's key signed the page" '[ "$(reply "$sig")" = ok ]'
SIGNED_BY=BBBB
check "another key did: refused" '[ "$(reply "$sig")" = err ]'
one='{"effect":"publish-tools-list","before":"","after":"{\"a\":1}\n"}'
echo 'edited' >"$L/flake.nix"
check "a checkout with other changes is left alone" '[ "$(reply "$one")" = err ] && [ ! -e "$L/site/tools.json" ]'
git -C "$L" checkout -q -- flake.nix
check "the first list is written, and git knows it" \
  '[ "$(reply "$one")" = ok ] && [ "$(cat "$L/site/tools.json")" = "{\"a\":1}" ] && git -C "$L" ls-files --error-unmatch site/tools.json >/dev/null'
commit='{"effect":"commit","paths":["site/tools.json"],"message":["tools: x"]}'
check "it is committed alone" \
  '[ "$(reply "$commit")" = sha ] && [ "$(git -C "$L" show --name-only --format= HEAD)" = site/tools.json ]'
check "a list that changed meanwhile is not overwritten" \
  '[ "$(reply "$one")" = err ] && [ "$(cat "$L/site/tools.json")" = "{\"a\":1}" ]'
check "nothing that is not JSON is written" \
  '! tool_step "{\"effect\":\"publish-tools-list\",\"before\":\"{\\\"a\\\":1}\\n\",\"after\":\"{\"}" >/dev/null && git -C "$L" diff --quiet HEAD --'
tools_head="$(git -C "$L" rev-parse HEAD)"
check "putting it back is a commit of its own" \
  '[ "$(reply "{\"effect\":\"revert\",\"commit\":\"$tools_head\"}")" = ok ] && [ ! -e "$L/site/tools.json" ] && [ "$(git -C "$L" rev-list --count HEAD)" = 3 ]'
check "a program that is not the list's is named" \
  '[ "$(tool_step "{\"effect\":\"verify-tools\",\"holds\":[{\"id\":\"codex\",\"program\":\"no-such-program\",\"version\":\"1.0.0\"}]}")" = "{\"reply\":\"list\",\"value\":[\"codex is not on 1.0.0\"]}" ]'

if [ "$fails" -ne 0 ]; then
  cat "$T/images.out"
  cat "$T/register.out" 2>/dev/null || true
  cat "$T/nf.out" "$T/apply-core.out" "$T/apply-op.out" "$T/reconcile.out" 2>/dev/null || true
  cat "$T/apply.out"
  cat "$T/tools.out"
  echo "$fails check(s) failed"
  exit 1
fi
echo "all checks passed"
