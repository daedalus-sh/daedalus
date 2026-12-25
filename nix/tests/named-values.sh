#!/usr/bin/env bash
# lib/plan/assets/named-values.sh, run as an app's start runs it.
set -euo pipefail
script=$1
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT

fail() {
  echo "FAILED: $*" >&2
  exit 1
}
same() { [ "$1" = "$2" ] || fail "$3: '$1' is not '$2'"; }

out=$root/values
key=$root/key.env
start() { # what the app's start does; its words in $root/said
  {
    echo "VALUES=$out"
    cat "$script" -
  } >"$root/start" <<SAYS
text 'redis://:'
secret key '$key' KEY
text '@cache/\$HOME \`x\`'
variable CACHE
secret key '$key' KEY
variable KEY_AGAIN
text 'key: "'
secret key '$key' KEY
text '"
last: line'
file keys
SAYS
  bash -euo pipefail "$root/start" >"$root/said" 2>&1
}

# The last line that sets it, whole: an = in it, no line break after it.
printf '# KEY=no\nOTHER=x\nKEY=old\nNOKEY=x\nKEY=a=b #c' >"$key"
start || fail "the first start: $(cat "$root/said")"
same "$(cat "$out/env")" 'CACHE=redis://:a=b #c@cache/$HOME `x`
KEY_AGAIN=a=b #c' "the variables"
printf 'key: "a=b #c"\nlast: line' | cmp - "$out/file-keys" || fail "the file"
same "$(stat -c %a "$out" "$out/env" "$out/file-keys" | xargs)" "700 600 444" "who may read them"
same "$(cat "$root/said")" "" "its words"

# Asked again it says the same, and a new value is used.
start || fail "the second start"
same "$(wc -l <"$out/env")" 2 "variables after the second start"
printf 'KEY=new\n' >"$key"
start || fail "a new value"
grep -qx 'KEY_AGAIN=new' "$out/env" || fail "the old value stayed"

# Not there, or empty: the app does not start, and nothing of before is left.
for left in gone empty other; do
  rm -f "$key"
  [ "$left" != empty ] || printf 'KEY=\n' >"$key"
  [ "$left" != other ] || printf 'OTHER=x\n' >"$key"
  ! start || fail "$left: the app started"
  same "$(cat "$root/said")" "The secret \"key\" is empty or not there, and the app's settings need it. The app was not started." "$left"
  same "$(find "$out" -type f | xargs)" "" "$left: something was left"
done

# What would end a file's text early stops it, and is never printed.
for bad in 'se"cret' "se'cret" 'se\cret' $'se\tcret' $'secret\r'; do
  printf 'KEY=%s\n' "$bad" >"$key"
  ! start || fail "the app started with $bad"
  same "$(cat "$root/said")" "The secret \"key\" has a quote, a backslash or a line break in it, and the app's file \"keys\" cannot hold that. The app was not started." "$bad"
  [ ! -e "$out/file-keys" ] || fail "a file was written with $bad"
done
echo "named-values: all well"
