#!/usr/bin/env bash
# Run with the controller build's daedalus-agent on PATH. Fake all external
# effects, including Git. Use real credential parsing, pin editing, lock,
# Rust machines, trace replay, status publication and journal writes.
set -euo pipefail
host="$(cd "$(dirname "$0")/../stacks/daedalus/host" && pwd)"
root="$(mktemp -d)"
trap 'rm -rf -- "$root"' EXIT
export root CREDENTIALS_DIRECTORY="$root" VERBS_DIR="$root/verbs" FLAKE="$root/config" \
  SITE_DIR="$root/config/site" LOCKFILE="$root/rebuild.lock" WORKSPACES_DIR="$root/projects" \
  PINS="$root/pins" GIT_EMAIL="test@example.org" UPDATES_TRACE="$root/trace"
clone="$WORKSPACES_DIR/engine"
mkdir -p "$VERBS_DIR/maintenance" "$SITE_DIR" "$clone/.git" "$clone/nix/platform/claude-code"
jq -cn --arg url "file://$clone" '{nodes:{root:{inputs:{daedalus:"engine"}},engine:{original:{type:"git",url:$url,ref:"main"}}}}' >"$FLAKE/flake.lock"

cat >"$PINS" <<'PINS'
{"game":{"container":"game","verify":"check-game","dataset":"tank/game","fields":{
  "version":{"value":"1.2","binding":"gameVersion","pattern":"[0-9]+\\.[0-9]+"},
  "build":{"value":"1","binding":"gameBuild","pattern":"[0-9]+"}}}}
PINS
cat >"$root/mock" <<'MOCK'
# No external command can perform an update.
git_op() {
  shift
  case "$1" in
  grep) grep -cE -- "$5" "$FLAKE/game.nix" | sed 's/^/game.nix:/' ;;
  rev-parse) if [ "${2-}" = --abbrev-ref ]; then echo main; else echo abc1234; fi ;;
  symbolic-ref) echo refs/heads/main ;;
  rev-list) echo 0 ;;
  diff)
    # Per-binding checks pass. Only an unscoped diff sees another file.
    case "$CASE:$*" in
    "unrelated-worktree:diff --quiet HEAD --"|"unrelated-index:diff --cached --quiet HEAD --") return 1 ;;
    esac
    [ "$CASE" != dirty ]
    ;;
  push) echo push >>"$root/calls"; [ "$CASE" != push-fail ] ;;
  -c) echo "$5" >>"$root/calls" ;;
  fetch|merge) echo "$1" >>"$root/calls" ;;
  *) exit 77 ;;
  esac
}
quiet_begin() { :; }
nixos-rebuild() { echo "$1" >>"$root/calls"; [ "$CASE" != build-fail ]; }
reboot_required() { if [ "$CASE" = pending ]; then echo kernel; else return 1; fi; }
systemctl() { echo stop >>"$root/calls"; [ "$CASE" != stop-fail ]; }
zfs() { echo "$1" >>"$root/calls"; }
timeout() {
  echo verify >>"$root/calls"
  [[ "$*" = "1200 env NEW_BUILD=2 NEW_VERSION=1.3 check-game" ]] &&
    [ "$CASE" != bad ] && [ "$CASE" != stop-fail ]
}
curl() {
  if [ "${!#}" = "$RELEASES/latest" ]; then
    if [ "$CASE" = current ]; then echo 1.2.3; else echo 1.2.4; fi
    return 0
  fi
  echo download >>"$root/calls"
  while [ "$1" != -o ]; do shift; done
  echo '{"version":"1.2.4","platforms":{"test":{"binary":"test.zst"}}}' >"$2"
}
gpg() {
  case "$*" in
  *--import*) ;;
  *--fingerprint*) echo "fpr:::::::::$RELEASE_FPR:" ;;
  *--verify*)
    if [ "$CASE" = wrong-key ]; then echo '[GNUPG:] VALIDSIG OTHER'; else echo "[GNUPG:] VALIDSIG $RELEASE_FPR"; fi
    ;;
  *) exit 77 ;;
  esac
}
MOCK
for kind in version claude; do
  {
    printf '#!%s\nset -euo pipefail\n' "$(command -v bash)"
    cat "$host/lib.sh" "$host/update-trace.sh" "$host/maintenance-run.sh" "$root/mock" "$host/$kind-run.sh"
  } >"$root/$kind"
  chmod +x "$root/$kind"
done

run_case() {
  local script="$1" state="$3" phase="$4" rc=0
  export CASE="$2" MAINTENANCE_MODE="${5-update}"
  : >"$root/calls"
  : >"$UPDATES_TRACE"
  printf '  gameVersion = "1.2"; # pin\n  gameBuild = "1";\n' >"$FLAKE/game.nix"
  echo '{"version":"1.2.3","platforms":{"test":{"binary":"test.zst"}}}' >"$clone/nix/platform/claude-code/manifest.zst.json"
  if [ "$script" = version ]; then
    export UPDATE_KIND=version
    jq -cn --arg id "$CASE" '{id:$id,payload:({target:"game",values:{version:"1.3",build:"2"}} | tojson)}' >"$root/request"
  else
    export UPDATE_KIND=claude-code
    jq -cn --arg id "$CASE" '{id:$id,payload:"{}"}' >"$root/request"
  fi
  "$root/$script" || rc=$?
  if [ "$state" = 'done' ]; then [ "$rc" = 0 ]; else [ "$rc" != 0 ]; fi
  jq -e --arg id "$CASE" --arg state "$state" --arg phase "$phase" \
    '.id==$id and .state==$state and .phase==$phase' "$VERBS_DIR/$UPDATE_KIND-update-status.json" >/dev/null
  test -s "$VERBS_DIR/maintenance/maintenance-$CASE.jsonl"
  echo "passed $CASE"
}

run_case version good 'done' complete
grep -q 'gameVersion = "1.3"; # pin' "$FLAKE/game.nix"
grep -q 'gameBuild = "2";' "$FLAKE/game.nix"
grep -q '^push$' "$root/calls"
daedalus-agent updates-compare "$UPDATES_TRACE" "$VERBS_DIR" | jq -e '.verdict=="match"' >/dev/null
# The same ID is never submitted again.
if "$root/version" 2>/dev/null; then exit 1; fi
[ "$(grep -c '^push$' "$root/calls")" = 1 ]
run_case version bad failed verifying
[ "$(tail -4 "$root/calls")" = $'stop\nrollback\nrevert\nswitch' ]
run_case version stop-fail failed rolling-back
[ "$(tail -1 "$root/calls")" = stop ]
run_case version build-fail failed building
[ "$(tail -1 "$root/calls")" = revert ]
run_case version pending 'done' reboot-required
[ "$(tail -1 "$root/calls")" = revert ]
run_case version dirty failed writing
[ ! -s "$root/calls" ]
for unrelated in unrelated-worktree unrelated-index; do
  run_case version "$unrelated" failed committing
  [ ! -s "$root/calls" ]
  grep -q 'gameVersion = "1.2"; # pin' "$FLAKE/game.nix"
  grep -q 'gameBuild = "1";' "$FLAKE/game.nix"
  grep -q 'no binding published' "$VERBS_DIR/version-update-last.log"
done
run_case claude current 'done' no-change check
[ ! -s "$root/calls" ]
run_case claude newer failed resolving check
[ ! -s "$root/calls" ]
run_case claude wrong-key failed verifying
[ "$(tail -1 "$root/calls")" = download ]
run_case claude pin 'done' complete
[ "$(tail -1 "$root/calls")" = push ]
run_case claude push-fail failed committing
[ "$(tail -1 "$root/calls")" = push ]
jq -e '.version=="1.2.4"' "$clone/nix/platform/claude-code/manifest.zst.json" >/dev/null
