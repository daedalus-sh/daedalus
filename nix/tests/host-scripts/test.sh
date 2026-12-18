# shellcheck shell=bash disable=SC2016,SC2034
# (check() evaluates its condition, so the variables in it are single-quoted
# on purpose and read there.)
#
# The root verbs' git and rollback behaviour, run for real against temp
# repositories. Nothing here is root: the agents' privilege drop (setpriv) is
# stubbed to run the command as the caller, and nixos-rebuild, curl and gpg
# are stubs that record or fake what they would have done. Each case is the
# regression test for a bug that cost, or could have cost, the operator's
# work. Expects HOST (the agents' host/ directory) in the environment.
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

# ── 1. a refused push leaves a dirty engine clone byte-for-byte ────────────
echo "# claude-code-update: refused push"
O="$T/engine.git"
C="$T/engine"
git init -q --bare "$O"
printf '#!%s\necho "push refused by test" >&2\nexit 1\n' "$BASH" >"$O/hooks/pre-receive"
chmod +x "$O/hooks/pre-receive"
git clone -q "$O" "$C" 2>/dev/null
mkdir -p "$C/nix/platform/claude-code"
echo '{"version":"1.0.0","platforms":{"linux-x64":{"binary":"claude.zst"}}}' >"$C/nix/platform/claude-code/manifest.zst.json"
echo committed >"$C/work.txt"
git -C "$C" add -A
git -C "$C" commit -qm init
# Pushed past the hook: the bare repo takes this one push.
mv "$O/hooks/pre-receive" "$O/hooks/off"
git -C "$C" push -q origin main 2>/dev/null
mv "$O/hooks/off" "$O/hooks/pre-receive"
# The operator's work in progress: an unstaged edit, a staged new file, an
# untracked file.
echo "edited, not staged" >>"$C/work.txt"
echo staged >"$C/staged.txt"
git -C "$C" add staged.txt
echo untracked >"$C/untracked.txt"
before="$(tree_state "$C")"

F="$T/config"
mkdir -p "$F"
jq -n --arg u "file://$C" '{root: "root", nodes: {root: {inputs: {daedalus: "daedalus"}}, daedalus: {original: {type: "git", url: $u, ref: "main"}, locked: {rev: "x"}}}}' >"$F/flake.lock"
A="$T/apply"
W="$T/workspaces"
mkdir -p "$A" "$W" "$T/site"
mkdir -p "$A/creds"
jq -n '{id: "aaaa1", verb: "claude-code-update", selectors: {}, payload: ({actor: "test"} | tojson)}' >"$A/creds/request"

stub curl <<'EOF'
out=/dev/stdout
while [ "$#" -gt 0 ]; do
  case "$1" in -o) out="$2"; shift ;; http*) url="$1" ;; esac
  shift
done
case "$url" in
*/latest) echo 1.0.1 >"$out" ;;
*/manifest.zst.json) echo '{"version":"1.0.1","platforms":{"linux-x64":{"binary":"claude.zst"}}}' >"$out" ;;
*) echo fake >"$out" ;;
esac
EOF
stub gpg <<'EOF'
case " $* " in *" --fingerprint "*) echo "fpr:::::::::31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE:" ;; esac
exit 0
EOF

agent "$T/cc.sh" "" lib.sh update-trace.sh claude-code-update.sh
rc=0
# Traced (host/update-trace.sh), as `fleet.daedalus.updatesPlan = "compare"`
# runs it: the trace reads, and changes nothing the case checks.
UPDATES_TRACE="$T/cc-trace.jsonl" CREDENTIALS_DIRECTORY="$A/creds" VERBS_DIR="$A" FLAKE="$F" SITE_DIR="$T/site" WORKSPACES_DIR="$W" bash "$T/cc.sh" >"$T/cc.out" 2>&1 || rc=$?
check "the run fails" '[ "$rc" -ne 0 ]'
check "at committing, saying the commit was undone" \
  'jq -e ".state == \"failed\" and .phase == \"committing\" and (.error | test(\"undone\"))" "$A/claude-code-update-status.json" >/dev/null'
check "the clone is byte-for-byte as it was" '[ "$(tree_state "$C")" = "$before" ]'
check "the trace names every step, the refused push and its undo last" \
  '[ "$(jq -r "select(.t == \"step\") | .effect.effect" "$T/cc-trace.jsonl" | tr "\n" " ")" = "inspect-claude latest-release fetch-manifest fetch-signature fetch-key import-key key-fingerprints verify-signature acquire-workspace-lock fetch-clone ahead fast-forward read-manifest-version write-manifest commit push head-is undo-commit restore-manifest " ] &&
   jq -se "map(select(.t == \"step\")) | (.[0].reply.value.manifest.version == \"1.0.0\") and (.[2].reply.value == {version: \"1.0.1\", binary: \"claude.zst\"}) and (.[6].reply.value | index(\"31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE\") != null) and (.[14].effect.message | length == 3) and (.[15].reply.reply == \"err\")" "$T/cc-trace.jsonl" >/dev/null'
[ "$fails" -eq 0 ] || cat "$T/cc.out"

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

# ── 3. an Apply whose build fails never switches ──────────────────────────
echo "# apply: build failure"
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
mkdir -p "$A/creds"
jq -n '{id: "bbbb2", verb: "apply", selectors: {}, payload: ({commit: true, summary: "test", actor: "test", files: {"apps.json": "{\"apps\":\"new\"}\n"}} | tojson)}' \
  >"$A/creds/request"

stub nixos-rebuild <<'EOF'
echo "$1" >>"$CALLS"
[ "$1" != build ] || { echo "error: the build failed (test)"; exit 1; }
EOF
export CALLS="$T/rebuild-calls"
: >"$CALLS"

agent "$T/apply.sh" "VAULT_APP_SECRETS=()" lib.sh site-lib.sh apply.sh
rc=0
CREDENTIALS_DIRECTORY="$A/creds" VERBS_DIR="$A" PREV_DIR="$T/prev" FLAKE="$R" SITE_DIR="$R/site" ENGINE_CLONE="$T/none" \
  LOCKFILE="$T/rebuild.lock" SITE_LOCK="$T/site.lock" bash "$T/apply.sh" >"$T/apply.out" 2>&1 || rc=$?
check "the Apply fails" '[ "$rc" -ne 0 ]'
check "at building" 'jq -e ".state == \"failed\" and .phase == \"building\"" "$A/apply-status.json" >/dev/null'
check "nixos-rebuild only ever built" '[ "$(cat "$CALLS")" = build ]'
check "nothing was committed" '[ "$(git -C "$R" rev-parse HEAD)" = "$head_before" ]'
check "apps.json is back, index and work tree" \
  '[ "$(cat "$R/site/apps.json")" = "{\"apps\":\"old\"}" ] && git -C "$R" diff --quiet HEAD -- site'
check "the unrelated edit is untouched" '[ "$(cat "$R/other.nix")" = "{ edited = true; }" ]'

# The registry is now in the base. A hand edit without a commit and an old
# exporter at a new HEAD are both refused before backup or build.
: >"$CALLS"
for reason in digest format; do
  if [ "$reason" = digest ]; then
    jq -n '{id:"c1", verb:"apply", selectors:{},payload:({operation:"abcdef0123456789",base:{files:{"apps.json":("0"*64)}},files:{"apps.json":"{}"}}|tojson)}' >"$A/creds/request"
  else
    jq -n '{id:"c2", verb:"apply", selectors:{},payload:({files:{"apps.json":({managedBy:"daedalus",version:1,apps:{}}|tojson)}}|tojson)}' >"$A/creds/request"
  fi
  rc=0
  CREDENTIALS_DIRECTORY="$A/creds" VERBS_DIR="$A" PREV_DIR="$T/prev" FLAKE="$R" SITE_DIR="$R/site" ENGINE_CLONE="$T/none" \
    LOCKFILE="$T/rebuild.lock" SITE_LOCK="$T/site.lock" bash "$T/apply.sh" >"$T/apply.out" 2>&1 || rc=$?
  check "a stale apps.json $reason refuses the Apply before any write" \
    '[ "$rc" -ne 0 ] && [ ! -s "$CALLS" ] && jq -e ".state == \"failed\" and .phase == \"validating\" and (.error | contains(\"apps.json\"))" "$A/apply-status.json" >/dev/null && git -C "$R" diff --quiet HEAD -- site'
done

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

# ── 8. an image update reads its request from the run file ────────────────
# The run's id is the status's id (the page waits for it); a request naming
# nothing is refused in `validating`, before anything is pulled or edited.
echo "# image-update: the request is the run file's payload"
I="$T/image"
mkdir -p "$I/creds" "$I/verbs"
echo '{}' >"$I/pins.json"
agent "$T/image.sh" "VERBS_DIR=$I/verbs FLAKE=$T/none SITE_DIR=$T/none PINS=$I/pins.json" \
  lib.sh update-trace.sh image-lock.sh image-update.sh
jq -n '{id: "a1b2c3d4e5f60718", verb: "image-update", selectors: {}, payload: ({targets: [], actor: "t"} | tojson)}' \
  >"$I/creds/request"
rc=0
CREDENTIALS_DIRECTORY="$I/creds" bash "$T/image.sh" >/dev/null 2>&1 || rc=$?
check "an empty request fails in validating, under the run's id" \
  '[ "$rc" -eq 1 ] && jq -e ".id == \"a1b2c3d4e5f60718\" and .state == \"failed\" and .phase == \"validating\" and (.error | test(\"no container\"))" "$I/verbs/image-update-status.json" >/dev/null'


# Exercise the actual edit phase without resolving tags or activating a host.
(
  source "$HOST/lib.sh"
  # shellcheck source=/dev/null
  source "$HOST/update-trace.sh"
  source "$HOST/image-lock.sh"
  fail() { echo "$2" >&2; exit 1; }
  FLAKE="$I/checkout"
  PINS="$I/export"
  git init -q "$FLAKE"
  mkdir -p "$FLAKE/site"
  old="sha256:$(printf 'a%.0s' {1..64})"
  new="sha256:$(printf 'b%.0s' {1..64})"
  echo "image = \"example.org/app:one@$old\";" > "$FLAKE/image.nix"
  echo '{"demo":{}}' > "$PINS"
  MOVES="$(jq -cn --arg old "$old" --arg new "$new" '[{container:"demo",repo:"example.org/app",fromTag:"one",toTag:"two",fromDigest:$old,toDigest:$new,changed:true}]')"
  if (write_image_pins) 2>/dev/null; then exit 1; fi
  grep -qF "example.org/app:one@$old" "$FLAKE/image.nix"
  lock="$FLAKE/site/images.lock.json"
  echo '{"demo":{"pinnedIn":{"repo":"config","path":"site/images.lock.json"}}}' > "$PINS"
  if (write_image_pins) 2>/dev/null; then exit 1; fi
  jq -n --arg old "$old" '{managedBy:"daedalus",version:1,images:{demo:{repository:"example.org/app",tag:"one",digest:$old}}}' > "$lock"
  git -C "$FLAKE" add image.nix site/images.lock.json
  git -C "$FLAKE" commit -qm initial
  for source in '{"repo":"engine","path":"site/images.lock.json"}' '{"repo":"config","path":"image.nix"}'; do
    jq --argjson source "$source" '.other.pinnedIn = $source' "$PINS" > "$PINS.new"
    mv "$PINS.new" "$PINS"
    if (MOVES="$(jq -c '. + [.[0] | .container = "other"]' <<<"$MOVES")"; write_image_pins) 2>/dev/null; then exit 1; fi
    git -C "$FLAKE" diff --quiet
  done
  jq '.alias = .demo | .alias.pinnedIn.pinId = "demo"' "$PINS" > "$PINS.new"
  mv "$PINS.new" "$PINS"
  MOVES="$(jq -c '. + [.[0] | .container = "alias" | .toTag = "other"]' <<<"$MOVES")"
  if (write_image_pins) 2>/dev/null; then exit 1; fi
  git -C "$FLAKE" diff --quiet
  MOVES="$(jq -c '.[1].toTag = "two"' <<<"$MOVES")"
  write_image_pins
  test "$(head -1 "$lock")" = '{"managedBy":"daedalus","version":1,'
  jq -e --arg new "$new" '.images.demo | .tag == "two" and .digest == $new' "$lock" >/dev/null
  git -C "$FLAKE" diff --quiet -- image.nix
  if (write_image_pins) 2>/dev/null; then exit 1; fi
  git -C "$FLAKE" commit -qam updated
  # A manual commit landed after the preview. Refusal must preserve it.
  jq '.images.demo.tag = "manual"' "$lock" > "$lock.next"
  mv "$lock.next" "$lock"
  git -C "$FLAKE" commit -qam manual
  if (write_image_pins) 2>/dev/null; then exit 1; fi
  git -C "$FLAKE" diff --quiet
)
echo "ok   - lock-only updates, shared pins, mixed, dirty and stale batch refusal"
# ── 9. a version update reads its request from the run file ───────────────
echo "# version-update: the request is the run file's payload"
V="$T/version"
mkdir -p "$V/creds" "$V/verbs"
agent "$T/version.sh" "VERBS_DIR=$V/verbs FLAKE=$T/none SITE_DIR=$T/none PINS=$I/pins.json" \
  lib.sh update-trace.sh version-update.sh
jq -n '{id: "b2c3d4e5f6071829", verb: "version-update", selectors: {}, payload: "not json"}' \
  >"$V/creds/request"
rc=0
CREDENTIALS_DIRECTORY="$V/creds" bash "$T/version.sh" >/dev/null 2>&1 || rc=$?
check "a payload that is not a request fails in validating, under the run's id" \
  '[ "$rc" -eq 1 ] && jq -e ".id == \"b2c3d4e5f6071829\" and .state == \"failed\" and .phase == \"validating\" and (.error | test(\"no well-formed target\"))" "$V/verbs/version-update-status.json" >/dev/null'

# ── 10. a Claude Code pin run is the pin, then the rebuild, in one run ─────
# The `claude-code-update` verb names the engine update's unit: its script
# runs the pin first and goes on, under the same run id, only when the pin
# moved something. (The pin's own variables are its script's, as mkAgent
# embeds them; the engine's here name a configuration without the input, so
# its half ends in validating.)
echo "# claude-code-update: the pin, then the engine update"
rm -f "$O/hooks/pre-receive"
E="$T/engine-run"
mkdir -p "$E/verbs"
stub cc-pin <<EOF2
VERBS_DIR="$E/verbs" FLAKE="$T/config" SITE_DIR="$T/site" WORKSPACES_DIR="$T/workspaces" exec bash "$T/cc.sh"
EOF2
agent "$T/engine.sh" "VERBS_DIR=$E/verbs FLAKE=$T/none SITE_DIR=$T/none CLAUDE_CODE_PIN=$T/bin/cc-pin" \
  lib.sh update-trace.sh engine-update.sh
rc=0
CREDENTIALS_DIRECTORY="$T/apply/creds" bash "$T/engine.sh" >"$T/cc2.out" 2>&1 || rc=$?
check "the pin is done" \
  'jq -e ".id == \"aaaa1\" and .state == \"done\" and .phase == \"complete\"" "$E/verbs/claude-code-update-status.json" >/dev/null'
check "and the engine update ran next, under the same run" \
  '[ "$rc" -eq 1 ] && jq -e ".id == \"aaaa1\" and .state == \"failed\" and .phase == \"validating\"" "$E/verbs/engine-update-status.json" >/dev/null'
[ "$fails" -eq 0 ] || cat "$T/cc2.out"
rm -f "$E/verbs/engine-update-status.json"
rc=0
CREDENTIALS_DIRECTORY="$T/apply/creds" bash "$T/engine.sh" >"$T/cc3.out" 2>&1 || rc=$?
check "a pin with nothing to move ends the run, and no rebuild starts" \
  '[ "$rc" -eq 0 ] && jq -e ".phase == \"no-change\"" "$E/verbs/claude-code-update-status.json" >/dev/null && [ ! -e "$E/verbs/engine-update-status.json" ]'

# ── 11. the engine update reads its request from the run file ─────────────
echo "# engine-update: the request is the run file's payload"
mkdir -p "$E/creds"
jq -n '{id: "c3d4e5f607182930", verb: "engine-update", selectors: {}, payload: ({actor: "t"} | tojson)}' \
  >"$E/creds/request"
rc=0
CREDENTIALS_DIRECTORY="$E/creds" bash "$T/engine.sh" >/dev/null 2>&1 || rc=$?
check "a configuration without the input fails in validating, under the run's id" \
  '[ "$rc" -eq 1 ] && jq -e ".id == \"c3d4e5f607182930\" and .state == \"failed\" and .phase == \"validating\"" "$E/verbs/engine-update-status.json" >/dev/null'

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

# A stale Apply: a draft rendered before the last two policy edits, so its
# nodes.json is the old one. With the controller as the writer the Apply
# never writes it: the newer revision survives, and the rest of the draft
# lands.
stub nixos-rebuild <<'EOF'
echo "$1" >>"$CALLS"
EOF
: >"$CALLS"
AN="$T/applynodes"
mkdir -p "$AN/creds"
jq -n --rawfile n "$V3" '{id: "an1", verb: "apply", selectors: {}, payload: ({commit: true, summary: "iris: lab", actor: "test", files: {"apps.json": "{\"schemaVersion\":2,\"apps\":{\"iris\":{\"stage\":\"lab\"}}}\n", "nodes.json": $n}} | tojson)}' \
  >"$AN/creds/request"
agent "$T/apply-core.sh" 'VAULT_APP_SECRETS=() NODES_WRITER=core; quiet_begin() { :; }; quiet_end() { :; }' lib.sh site-lib.sh apply.sh
newest="$(committed_sha)"
h3="$(git -C "$N" rev-parse HEAD)"
rc=0
CREDENTIALS_DIRECTORY="$AN/creds" VERBS_DIR="$AN" PREV_DIR="$NP" FLAKE="$N" SITE_DIR="$N/site" ENGINE_CLONE="$T/none" \
  LOCKFILE="$T/rebuild.lock" SITE_LOCK="$T/site.lock" bash "$T/apply-core.sh" >"$T/apply-core.out" 2>&1 || rc=$?
check "a stale Apply completes, saying the payload's nodes.json was not written" \
  '[ "$rc" -eq 0 ] && jq -e ".state == \"done\" and .phase == \"complete\"" "$AN/apply-status.json" >/dev/null && grep -q "nodes.json in the payload is not written" "$T/apply-core.out"'
check "the newer policy revision survives; the Apply's commit holds apps.json alone" \
  '[ "$(committed_sha)" = "$newest" ] && cmp -s "$N/site/nodes.json" "$V2" && [ "$(git -C "$N" diff --name-only "$h3" HEAD)" = site/apps.json ] && [ "$(git -C "$N" log -1 --format=%s)" = "apps: iris: lab" ]'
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

# Exercise the real minter, narrow grant and revocation code with stubbed
# signing and HTTP. Never let this test reach a key or the network.
actions_case() (
  local scenario="$1" want="$2" rc=0
  local OWNER=example OWNER_ID=12
  local run="$T/actions-$scenario"
  mkdir -p "$run/tmp" "$run/out"
  export TMPDIR="$run/tmp"
  # shellcheck source=/dev/null
  source "$HOST/github-lib.sh"
  # shellcheck source=/dev/null
  source "$HOST/github-actions-grant.sh"
  gh_jwt() { printf 'mock.jwt.signature'; }
  gh_api() {
    printf '%s ' "$1" >>"$run/trace"
    GH_STATUS=200
    case "$1 $2" in
    'GET /app/installations?per_page=100')
      jq -n --arg s "$scenario" '[{id:99, account:{login:"Example",id:12}}]
        | if $s=="wrong-installation" then .[0].id=11
          elif $s=="wrong-account" then .[0].account.id=13
          elif $s=="suspended" then .[0].suspended_at="today" else . end' >"$GH_TMP/body"
      ;;
    'POST /app/installations/99/access_tokens')
      jq -e '. == {repository_ids:[45],permissions:{metadata:"read",actions:"read",contents:"read"}}' "$4" >/dev/null || return 1
      GH_STATUS=201
      jq --arg s "$scenario" '{token:"mock-secret",expires_at:(now+600|todateiso8601),permissions}
        | if $s=="write" then .permissions.checks="write"
          elif $s=="expired" then .expires_at=(now|todateiso8601) else . end' "$4" >"$GH_TMP/body"
      ;;
    'GET /installation/repositories?per_page=2')
      grep -q 'Bearer mock-secret' "$3" || return 1
      jq -n --arg s "$scenario" '{total_count:1,repositories:[{id:45,owner:{id:12},full_name:"Example/demo"}]}
        | if $s=="other" then .total_count=2
          elif $s=="renamed" then .repositories[0].full_name="Example/other"
          elif $s=="replaced" then .repositories[0].id=46
          elif $s=="transferred" then .repositories[0].owner.id=13 else . end' >"$GH_TMP/body"
      ;;
    'DELETE /installation/token')
      grep -q 'Bearer mock-secret' "$3" || return 1
      [ "$scenario" != revoke-failed ] || return 1
      GH_STATUS=204
      ;;
    *) return 1 ;;
    esac
  }
  gh_actions_check() {
    printf 'READ ' >>"$run/trace"
    [ "$(stat -c %a "$1/grant.json")" = 400 ] &&
      [ "$(ls -A "$1")" = grant.json ] &&
      jq -e '.repo=="example/demo" and .installation==99 and .generation>0 and
        .expiresAt>now and .token=="mock-secret" and .permissions.actions=="read"' "$1/grant.json" >/dev/null &&
      [ "$scenario" != reader-failed ]
  }
  gh_actions_with_grant demo 45 99 "$run/out" "$(id -u)" >"$run/log" 2>&1 || rc=$?
  [ "$(cat "$run/trace")" = "$want " ] &&
    [ -z "$(ls -A "$run/tmp")" ] && [ -z "$(ls -A "$run/out")" ] &&
    ! grep -Eq 'mock-secret|mock.jwt' "$run/log" &&
    { if [ "$scenario" = ok ]; then [ "$rc" = 0 ]; else [ "$rc" != 0 ]; fi; }
)
for scenario in wrong-installation wrong-account suspended; do
  check "Actions refuses $scenario before minting" 'actions_case "$scenario" "GET"'
done
for scenario in write expired; do
  check "Actions revokes $scenario before use" 'actions_case "$scenario" "GET POST DELETE"'
done
for scenario in other renamed replaced transferred; do
  check "Actions refuses $scenario repository scope" 'actions_case "$scenario" "GET POST GET DELETE"'
done
for scenario in ok reader-failed revoke-failed; do
  check "Actions always cleans up and propagates status ($scenario)" 'actions_case "$scenario" "GET POST GET READ DELETE"'
done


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

# ── 16. the controller's Apply: its base, its operation, its reconcile ─────
# Wave 6.5.4 (agent controller/api/apply.rs): an Apply the controller planned
# carries an operation and the base it read. A base that moved is refused
# before a byte is written; a commit carries the operation as a trailer, and
# apply-reconcile finds it again by that alone.
echo "# apply: the controller's operation"
stub daedalus-agent <<'EOF'
[ "$1" = outcome ] || exit 2
printf '%s %s\n' "$2" "$3" >>"$LOGGED"
printf '%s\n' "$3"
EOF
: >"$LOGGED"
stub nixos-rebuild <<'EOF'
echo "$1" >>"$CALLS"
EOF
: >"$CALLS"
O="$T/opconf"
mkdir -p "$O/site" "$T/opprev"
git init -q "$O"
echo '{"a":1}' >"$O/site/site.json"
git -C "$O" add -A
git -C "$O" commit -qm init
op_head="$(git -C "$O" rev-parse HEAD)"
op_site="$(sha256sum <"$O/site/site.json" | cut -d' ' -f1)"
agent "$T/apply-op.sh" 'VAULT_APP_SECRETS=(); quiet_begin() { :; }; quiet_end() { :; }' lib.sh site-lib.sh apply.sh
agent "$T/reconcile.sh" 'set -euo pipefail' lib.sh site-lib.sh apply-reconcile.sh
# $1 the run, $2 the operation, $3 the base.
op_apply() {
  local A="$T/op-$1"
  mkdir -p "$A/creds"
  jq -n --arg id "$1" --arg op "$2" --argjson base "$3" \
    '{id: $id, verb: "apply", selectors: {}, payload: ({commit: true, summary: "timezone", actor: "test", operation: $op, base: $base, files: {"site.json": "{\"a\":2}\n"}} | tojson)}' \
    >"$A/creds/request"
  op_rc=0
  CREDENTIALS_DIRECTORY="$A/creds" VERBS_DIR="$A" PREV_DIR="$T/opprev" FLAKE="$O" SITE_DIR="$O/site" ENGINE_CLONE="$T/none" \
    LOCKFILE="$T/rebuild.lock" SITE_LOCK="$T/site.lock" bash "$T/apply-op.sh" >"$T/apply-op.out" 2>&1 || op_rc=$?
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
op_apply op1 "$OP1" "$(jq -nc --arg h "$op_head" '{head: $h, files: {"site.json": ("0" * 64)}}')"
check "a moved base is refused before anything is written" \
  '[ "$op_rc" -ne 0 ] && jq -e ".state == \"failed\" and .phase == \"validating\" and (.error | startswith(\"stale: site/site.json changed\")) and .operation == \"$OP1\"" "$T/op-op1/apply-status.json" >/dev/null && [ "$(git -C "$O" rev-parse HEAD)" = "$op_head" ] && [ "$(cat "$O/site/site.json")" = "{\"a\":1}" ] && [ ! -s "$CALLS" ]'
op_apply op1b "$OP1" "$(jq -nc --arg h "$(printf 'f%.0s' {1..40})" --arg s "$op_site" '{head: $h, files: {"site.json": $s}}')"
check "a moved HEAD is refused too" \
  '[ "$op_rc" -ne 0 ] && jq -e ".error | startswith(\"stale: the checkout\")" "$T/op-op1b/apply-status.json" >/dev/null && [ "$(git -C "$O" rev-parse HEAD)" = "$op_head" ]'
op_reconcile "$OP1" "$op_head"
check "an operation that wrote nothing reconciles absent" 'grep -qx "done absent" "$LOGGED"'
OP2=fedcba9876543210
op_apply op2 "$OP2" "$(jq -nc --arg h "$op_head" --arg s "$op_site" '{head: $h, files: {"site.json": $s, "nodes.json": "absent"}}')"
check "the base holds: the Apply commits with the operation's trailer" \
  '[ "$op_rc" -eq 0 ] && jq -e ".state == \"done\" and .operation == \"$OP2\"" "$T/op-op2/apply-status.json" >/dev/null && git -C "$O" log -1 --format=%B | grep -qx "Daedalus-Operation: $OP2" && [ "$(cat "$O/site/site.json")" = "{\"a\":2}" ]'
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
mkdir -p "$T/op-plain/creds"
jq -n '{id: "plain", verb: "apply", selectors: {}, payload: ({commit: true, summary: "s", actor: "test", files: {"site.json": "{\"a\":3}\n"}} | tojson)}' >"$T/op-plain/creds/request"
rc=0
CREDENTIALS_DIRECTORY="$T/op-plain/creds" VERBS_DIR="$T/op-plain" PREV_DIR="$T/opprev" FLAKE="$O" SITE_DIR="$O/site" ENGINE_CLONE="$T/none" \
  LOCKFILE="$T/rebuild.lock" SITE_LOCK="$T/site.lock" bash "$T/apply-op.sh" >"$T/apply-op.out" 2>&1 || rc=$?
check "the app's own Apply carries no operation and no trailer" \
  '[ "$rc" -eq 0 ] && jq -e ".operation == \"\"" "$T/op-plain/apply-status.json" >/dev/null && ! git -C "$O" log -1 --format=%B | grep -q Daedalus-Operation'


# ── 17. the 6.7.2 comparisons are counted by kind and verdict ─────────────
# host/updates-compare.sh keeps each verdict line and counts it in $COUNTS,
# which the controller exports (agent src/controller/updates_plan.rs). The
# comparison itself is the agent's (its own tests); the stub prints a verdict.
echo "# updates-compare: the counter"
stub daedalus-agent <<'EOF2'
[ "$1" = updates-compare ] || exit 2
case "$(head -c 5 "$2")" in
  match) echo '{"verdict":"match","steps":3,"run":"r","kind":"image"}' ;;
  *) exit 1 ;;
esac
EOF2
U="$T/uc"
mkdir -p "$U/trace"
echo match >"$U/trace/a.jsonl"
echo match >"$U/trace/b.jsonl"
echo broken >"$U/trace/c.jsonl"
for r in a b c; do
  TRACE_DIR="$U/trace" VERBS_DIR="$U" RESULTS="$U/results.jsonl" COUNTS="$U/counts.json" \
    bash "$HOST/updates-compare.sh" "$r" >/dev/null 2>&1
done
check "two matches and an unreadable comparison are counted" \
  '[ "$(jq -c . "$U/counts.json")" = "{\"image\":{\"match\":2},\"unknown\":{\"invalid\":1}}" ]'
check "every verdict is kept as a line" '[ "$(wc -l <"$U/results.jsonl")" -eq 3 ]'
check "the counter is readable by the controller" '[ "$(stat -c %a "$U/counts.json")" = 644 ]'

if [ "$fails" -ne 0 ]; then
  cat "$T/register.out" 2>/dev/null || true
  cat "$T/nf.out" "$T/apply-core.out" "$T/apply-op.out" "$T/reconcile.out" 2>/dev/null || true
  cat "$T/apply.out"
  echo "$fails check(s) failed"
  exit 1
fi
echo "all checks passed"
