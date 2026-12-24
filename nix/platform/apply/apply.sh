# shellcheck shell=bash
# fleet-apply — land EVERYTHING in both checkouts on the running system, then
# record it: the engine clone first (commit, check, push), the lock onto it,
# then this configuration (format, stage, build, test, switch, commit, push).
#
# Parameters (from the wrapper): RUNNER (fleet-runner), CONFIG (the
# configuration checkout), ENGINE (the engine clone), HOST (the
# nixosConfiguration), LOCKFILE (the rebuild lock the weekly autoupgrade and
# daedalus's Apply also take).
#
# Every change in both trees is taken, `git add -A`: read `git status` in each
# before running it. It stops at the first thing that fails, and takes back
# its local commit here; what it already pushed in the engine stays.

usage() {
  cat <<EOF
usage: fleet-apply [-m MESSAGE] [--skip-checks]

Commits and pushes every change in the engine clone ($ENGINE) and in the
configuration ($CONFIG), moves the lock onto the engine's HEAD, and makes it
live: build, \`test\`, a check for units that newly failed, then
\`switch\`. A reboot-level change is staged with \`boot\` instead and says so.

  -m MESSAGE     the commit message, in both repos (default: what changed)
  --skip-checks  skip the engine's \`nix flake check\` (run when its nix changed)
EOF
}

msg=""
checks=1
while [ "$#" -gt 0 ]; do
  case "$1" in
  -m)
    [ "$#" -ge 2 ] || {
      usage >&2
      exit 2
    }
    msg=$2
    shift 2
    ;;
  --skip-checks)
    checks=0
    shift
    ;;
  -h | --help)
    usage
    exit 0
    ;;
  *)
    usage >&2
    exit 2
    ;;
  esac
done

step() { printf '\n\033[1m▸ %s\033[0m\n' "$*"; }
say() { printf '  %s\n' "$*"; }
die() {
  printf '\n\033[31m✗ %s\033[0m\n' "$*" >&2
  exit 1
}

[ "$(id -u)" -ne 0 ] || die "run it as yourself, not root: git stays yours, and it asks sudo for the rebuild alone"

# One rebuild at a time, box-wide. The file is root's; a read-only fd locks.
[ -e "$LOCKFILE" ] || sudo install -m 0644 /dev/null "$LOCKFILE"
exec 9<"$LOCKFILE"
if ! flock -n 9; then
  say "another rebuild holds the lock (autoupgrade or a daedalus Apply); waiting…"
  flock 9
fi

# "stacks/intercept, flake.lock" — the top two path levels of what is staged.
summary() {
  git diff --cached --name-only | awk -F/ '{ print (NF > 2 ? $1 "/" $2 : $0) }' | sort -u | head -6 | paste -sd, - | sed 's/,/, /g'
}

# ── the engine ──────────────────────────────────────────────────────────────

step "engine — $ENGINE"
cd "$ENGINE" || die "no engine clone at $ENGINE"
[ "$(git symbolic-ref --short HEAD)" = main ] || die "the engine is not on main"
git fetch -q origin main
git merge-base --is-ancestor origin/main HEAD ||
  die "the engine is behind or diverged from origin/main; pull or rebase it first"

git add -A
if git diff --cached --quiet; then
  say "nothing to commit"
else
  git commit -q -m "${msg:-apply: $(summary)}"
  say "committed $(git log -1 --format='%h %s')"
fi

if [ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]; then
  # Nix the box builds changed: the engine's own gates, as CI runs them.
  if git diff --name-only origin/main HEAD | grep -E '^(nix/|flake\.(nix|lock)$|statix\.toml$|example-host/)' >/dev/null; then
    step "engine checks (its nix changed)"
    nix fmt >/dev/null 2>&1 || die "nix fmt failed in the engine"
    git diff --quiet || die "nix fmt reformatted engine files; review them (git -C $ENGINE diff) and rerun"
    if [ "$checks" -eq 1 ]; then
      nix flake check || die "the engine's nix flake check failed (nothing pushed)"
    else
      say "nix flake check skipped"
    fi
  fi
  git push -q origin main
  say "pushed $(git rev-parse --short HEAD)"
else
  say "already pushed: $(git rev-parse --short HEAD)"
fi
engine_rev=$(git rev-parse HEAD)

# ── the configuration ───────────────────────────────────────────────────────

step "configuration — $CONFIG"
cd "$CONFIG" || die "no configuration at $CONFIG"
[ "$(git symbolic-ref --short HEAD)" = main ] || die "the configuration is not on main"

locked=$(jq -r '.nodes.daedalus.locked.rev' flake.lock)
if [ "$locked" != "$engine_rev" ]; then
  nix flake update daedalus 2>&1 | sed 's/^/  /'
  [ "$(jq -r '.nodes.daedalus.locked.rev' flake.lock)" = "$engine_rev" ] ||
    die "flake.lock did not move onto the engine's HEAD"
else
  say "lock already on engine ${engine_rev:0:8}"
fi

nix fmt >/dev/null 2>&1 || die "nix fmt failed"
git add -A

# Commit BEFORE building: the generation records the commit it was built from
# (system.configurationRevision), so a build of a staged tree would name the
# previous commit plus "-dirty". The commit stays local until the switch
# succeeded; any failure below takes it back, leaving the changes staged.
committed=0
if git diff --cached --quiet; then
  say "nothing new to commit"
else
  git commit -q -m "${msg:-apply: $(summary)}"
  committed=1
  say "committed $(git log -1 --format='%h %s') (pushed once live)"
fi
fail() {
  if [ "$committed" -eq 1 ]; then
    git reset -q --soft HEAD~1
    say "took the local commit back; your changes are staged again"
  fi
  die "$*"
}

step "build"
toplevel=$(nix build --no-link --print-out-paths "$CONFIG#nixosConfigurations.$HOST.config.system.build.toplevel") ||
  fail "the build failed"
say "$toplevel"

reboot=0
if ! guard=$(fleet-switch-guard "$toplevel"); then
  reboot=1
  printf '%s\n' "$guard" | sed 's/^/  /'
fi

failed_units() { systemctl --failed --plain --no-legend | awk '{ print $1 }' | sort; }

if [ "$reboot" -eq 1 ]; then
  step "reboot-level change: staging it as the next boot"
  sudo "$RUNNER" apply boot "$CONFIG#$HOST" || fail "the boot activation failed"
else
  step "test: live, but not the next boot"
  before=$(failed_units)
  sudo "$RUNNER" apply test "$CONFIG#$HOST" ||
    fail "the test activation failed (the system may run part of the new generation; a reboot returns to the last switched one)"
  new=$(comm -13 <(printf '%s\n' "$before") <(failed_units) | sed '/^$/d')
  if [ -n "$new" ]; then
    printf '%s\n' "$new" | sed 's/^/  failed: /'
    fail "units failed after the test activation; not switching (fix, rerun; a reboot returns to the last switched generation)"
  fi
  say "no unit newly failed"

  step "switch: live, and the next boot"
  sudo "$RUNNER" apply switch "$CONFIG#$HOST" || fail "the switch activation failed"
fi

step "push"
if [ -n "$(git log --oneline '@{upstream}..HEAD' 2>/dev/null)" ]; then
  git push -q
  say "pushed $(git rev-parse --short HEAD)"
else
  say "already pushed"
fi

if [ "$reboot" -eq 1 ]; then
  printf '\n\033[33m⚠ live now: nothing new. Reboot to run it (sudo fleet-upgrade-preflight --target %s first).\033[0m\n' "$toplevel"
else
  printf '\n\033[32m✓ live (%s), committed and pushed.\033[0m Containers that die after start show in podman ps, not here.\n' "$(git rev-parse --short HEAD)"
fi
