#!/usr/bin/env bash
# lib/plan/assets/made-secret.sh, run as an app's start runs it, over
# directories of its own: a secret is made once, and one that is gone is never
# made again. Every tool that changes the disk can be the last thing that
# happens before the power goes.
set -euo pipefail
script=$1
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
real=$PATH
export root real
mkdir "$root/bin"
for tool in mkdir mktemp mv sync openssl; do
  echo "#!$BASH" >"$root/bin/$tool"
  cat >>"$root/bin/$tool" <<'SHIM'
export PATH=$real
tool=${0##*/}
n=$(($(cat "$root/step") + 1))
echo "$n" >"$root/step"
[ "${CUT-}" != "$n before" ] || kill -9 0
[ "$tool:${NO_NOTE-}" != "mktemp:1" ] || [[ "$*" != *.made.* ]] || exit 1
"$tool" "$@" || exit
echo "$tool $*" >>"$root/log"
[ "${CUT-}" != "$n after" ] || kill -9 0
SHIM
  chmod +x "$root/bin/$tool"
done

fail() {
  echo "FAILED: $*" >&2
  exit 1
}
same() { [ "$1" = "$2" ] || fail "$3: '$1' is not '$2'"; }

dir=$root/state/photos
value=$dir/own.env
note=$dir/own.made
start() { # what the app's start does; its words in $root/said
  echo 0 >"$root/step"
  : >"$root/log"
  FILE=$value NAME=own VARIABLE=KEY PATH=$root/bin:$real \
    setsid --wait bash -euo pipefail "$script" >"$root/said" 2>&1
}
clean() { rm -rf -- "$root/state"; }
noted() { grep -qxE '[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z' "$note"; }

# The first start: value, flushed, then its note, flushed.
start || fail "the first start: $(cat "$root/said")"
grep -qxE 'KEY=[0-9a-f]{64}' "$value" || fail "not a value"
noted || fail "no note"
same "$(stat -c %a "$dir" "$value" "$note" | xargs)" "700 600 600" "who may read it"
same "$(sed -E "s#$dir/##g; s/\.[A-Za-z0-9]{6}\b/.new/g; /^(openssl|mkdir)/d" "$root/log" | xargs)" \
  "mktemp own.env.new sync own.env.new mv own.env.new own.env sync -f own.env mktemp own.made.new sync own.env own.made.new mv own.made.new own.made sync -f own.made" \
  "the order"
steps=$(cat "$root/step")
was=$(cat "$value")
when=$(cat "$note")

# The next one changes nothing at all.
start || fail "the second start"
same "$(cat "$root/log")" "" "the second start wrote"
same "$(cat "$value")" "$was" "the value"

# Gone, or emptied: no other is made, however often it is asked.
printf '2026-05-03T10:00:00Z\n' >"$note"
for left in gone empty gone; do
  rm -f "$value"
  [ "$left" = gone ] || printf 'KEY=\n' >"$value"
  ! start || fail "$left: the app started"
  same "$(cat "$root/said")" "Its secret \"own\" is missing. Daedalus made it on 3 May 2026 and will not make another, because the old one opens what the app has kept. Bring $value back from a copy, and the app starts by itself." "$left"
  ! grep -qs '=.' "$value" || fail "$left: another value was made"
  same "$(find "$dir" -name 'own.env.*')" "" "$left: something was left"
done
# A note that says nothing, or nonsense, is still a note.
for text in '' 'yesterday-ish'; do
  printf '%s' "$text" >"$note"
  ! start || fail "a note of '$text' let the app start"
  grep -q 'Daedalus made it and will not' "$root/said" || fail "words: $(cat "$root/said")"
done
# Brought back: used as it is.
printf '%s\n' "$was" >"$value"
start || fail "the value is back"
same "$(cat "$value")" "$was" "the value brought back"

# One from before notes: kept as it is, noted once, with its own date.
clean
mkdir -p "$dir"
printf 'KEY=old\n' >"$value"
chmod 0400 "$value"
touch -d 2025-01-02T03:04:05Z "$value"
before=$(stat -c '%i %a %u %g %Y' "$value")
NO_NOTE=1 start || fail "a note that cannot be written stopped the app"
[ ! -e "$note" ] || fail "a note was written"
grep -q 'tried again at the next start' "$root/said" || fail "nothing was said of it"
start || fail "a secret from before"
same "$(cat "$note")" "2025-01-02T03:04:05Z" "its date"
same "$(stat -c '%i %a %u %g %Y' "$value")" "$before" "the old value was touched"

# One it may not read is not one that is missing (root reads everything).
if [ "$(id -u)" != 0 ]; then
  rm -f "$note"
  chmod 0000 "$value"
  ! start || fail "an unreadable secret let the app start"
  grep -q 'may not read it' "$root/said" || fail "words: $(cat "$root/said")"
  chmod 0400 "$value"
  same "$(cat "$value")" "KEY=old" "the unreadable value"
fi

# Both gone: made as the first time. Two containers at once make one.
clean
start || fail "after both were removed"
[ "$(cat "$value")" != "$was" ] || fail "the same value twice"
clean
mkdir -p "$dir"
echo 0 >"$root/step"
for _ in 1 2 3 4; do
  (FILE=$value NAME=own VARIABLE=KEY bash -euo pipefail "$script" && cat "$value") &
done >"$root/said"
wait
same "$(sort -u "$root/said" | wc -l)" 1 "values given to four at once"

# The power goes before and after each step of the first start. Whatever a
# start left on the disk is what the next one uses, and it always starts.
[ "$steps" -ge 8 ] || fail "only $steps steps"
for n in $(seq "$steps"); do
  for side in before after; do
    clean
    ! CUT="$n $side" start || fail "step $n $side: nothing was cut"
    left=$(cat "$value" 2>/dev/null || true)
    [ -n "$left" ] || [ ! -e "$note" ] || fail "step $n $side: a note with no value"
    start || fail "step $n $side: $(cat "$root/said")"
    [ -z "$left" ] || same "$(cat "$value")" "$left" "step $n $side: the value"
    noted || fail "step $n $side: no note"
  done
done
echo "made-secret: $steps steps cut, all well ($when)"
