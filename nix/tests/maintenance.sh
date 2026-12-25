#!/usr/bin/env bash
# Run with the controller build's daedalus-agent on PATH. Fake all external
# effects, including Git. Use real credential parsing, pin and list editing, lock,
# Rust machines, status publication and journal writes.
set -euo pipefail
host="$(cd "$(dirname "$0")/../stacks/daedalus/host" && pwd)"
root="$(mktemp -d)"
trap 'rm -rf -- "$root"' EXIT
export root CREDENTIALS_DIRECTORY="$root" VERBS_DIR="$root/verbs" FLAKE="$root/config" \
  SITE_DIR="$root/config/site" LOCKFILE="$root/rebuild.lock" WORKSPACES_DIR="$root/projects" \
  PINS="$root/pins" GIT_EMAIL="test@example.org"
mkdir -p "$VERBS_DIR/maintenance" "$SITE_DIR"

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
  ls-files|add) ;;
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
# The runner: check is a build, undo activates like apply.
fleet-runner() {
  case "$1" in check) echo build ;; *) echo "$2" ;; esac >>"$root/calls"
  [ "$CASE" != build-fail ]
}
reboot_required() { if [ "$CASE" = pending ]; then echo kernel; else return 1; fi; }
systemctl() { echo stop >>"$root/calls"; [ "$CASE" != stop-fail ]; }
zfs() { echo "$1" >>"$root/calls"; }
timeout() {
  echo verify >>"$root/calls"
  [[ "$*" = "1200 env NEW_BUILD=2 NEW_VERSION=1.3 check-game" ]] &&
    [ "$CASE" != bad ] && [ "$CASE" != stop-fail ]
}
# Where the system that runs has the program: the version of the case.
readlink() { echo "/nix/store/x-claude-code-$([ "$CASE" = wrong-system ] && echo 2.0.0 || echo 2.0.1)/bin/claude"; }
curl() {
  [ "$CASE" != unheard ] || return 22
  while [ "$1" != -o ]; do shift; done
  jq -cn '["linux-x64","linux-arm64","darwin-x64","darwin-arm64","win32-x64","win32-arm64"]
    | {version:"2.0.1", platforms:(map({key:., value:{binary:"claude.zst", checksum:("cd" * 32), size:9}}) | from_entries)}' >"$2"
}
gpg() {
  case "$*" in
  *--import*) ;;
  *--verify*)
    if [ "$CASE" = wrong-key ]; then echo '[GNUPG:] VALIDSIG OTHER'; else echo "[GNUPG:] VALIDSIG 31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE"; fi
    ;;
  *) exit 77 ;;
  esac
}
MOCK
for kind in version tools; do
  {
    printf '#!%s\nset -euo pipefail\n' "$(command -v bash)"
    cat "$host/lib.sh" "$host/update-site.sh" "$host/maintenance-run.sh" "$root/mock" "$host/$kind-run.sh"
  } >"$root/$kind"
  chmod +x "$root/$kind"
done

run_case() {
  local script="$1" state="$3" phase="$4" rc=0
  export CASE="$2"
  : >"$root/calls"
  printf '  gameVersion = "1.2"; # pin\n  gameBuild = "1";\n' >"$FLAKE/game.nix"
  if [ "$script" = version ]; then
    export UPDATE_KIND=version
    jq -cn --arg id "$script-$CASE" '{id:$id,payload:({target:"game",values:{version:"1.3",build:"2"}} | tojson)}' >"$root/request"
  else
    export UPDATE_KIND=tools
    # One tool, on this computer or only on another.
    jq -n --arg on "${5-home}" '{schemaVersion:1, tools:{"claude-code":{version:"2.0.0",
      builds:{"linux-x64":{sha256:("ab" * 32), size:7}}, computers:{($on):"install"}}}}' >"$SITE_DIR/tools.json"
    jq -cn --arg id "$script-$CASE" --arg v "${6-2.0.1}" \
      '{id:$id,payload:({change:{do:"update",tools:{"claude-code":$v}},actor:"ana"} | tojson)}' >"$root/request"
  fi
  "$root/$script" || rc=$?
  if [ "$state" = 'done' ]; then [ "$rc" = 0 ]; else [ "$rc" != 0 ]; fi
  jq -e --arg id "$script-$CASE" --arg state "$state" --arg phase "$phase" \
    '.id==$id and .state==$state and .phase==$phase' "$VERBS_DIR/$UPDATE_KIND-update-status.json" >/dev/null
  test -s "$VERBS_DIR/maintenance/maintenance-$script-$CASE.jsonl"
  echo "passed $script-$CASE"
}

run_case version good 'done' complete
grep -q 'gameVersion = "1.3"; # pin' "$FLAKE/game.nix"
grep -q 'gameBuild = "2";' "$FLAKE/game.nix"
grep -q '^push$' "$root/calls"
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
listed() { [ "$(jq -r '.tools["claude-code"] | .version + " " + (.before.version // "")' "$SITE_DIR/tools.json")" = "$1" ]; }
run_case tools current 'done' no-change home 2.0.0
[ ! -s "$root/calls" ]
for case in unheard wrong-key; do
  run_case tools "$case" failed resolving
  [ ! -s "$root/calls" ]
  listed "2.0.0 "
done
# Another computer's tool: written down and sent, and nothing is built here.
run_case tools elsewhere 'done' complete 0123456789abcdef
[ "$(tail -1 "$root/calls")" = push ]
if grep -q '^build$' "$root/calls"; then exit 1; fi
listed "2.0.1 2.0.0"
run_case tools here 'done' complete
[ "$(tail -3 "$root/calls")" = $'build\nswitch\npush' ]
run_case tools build-fail failed building
[ "$(tail -1 "$root/calls")" = revert ]
run_case tools wrong-system failed verifying
[ "$(tail -2 "$root/calls")" = $'revert\nswitch' ]
run_case tools dirty failed writing
[ ! -s "$root/calls" ]
