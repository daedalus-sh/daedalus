# shellcheck shell=bash
# Before an app starts: a secret this computer makes for it, made once. Runs as
# the user the app runs as. FILE is one line, VARIABLE=value; beside it `.made`
# says when. NAME is what the app calls it. What it prints is for a person.
#
# The value is on the disk before its note, and both before the app starts. A
# cut in between leaves a value nobody noted: it is used, and noted now. The
# other way round it would leave a note for a value no app ever had. A note
# whose value is gone stops the app: another value would not open its data.
#
# To rotate it: remove FILE and its note, then restart the app's container.

note=${FILE%.env}.made

present() { grep -qs '=.' "$FILE"; }

note_it() {
  local tmp
  tmp=$(mktemp "$note.XXXXXX") &&
    date -u -r "$FILE" +%Y-%m-%dT%H:%M:%SZ >"$tmp" &&
    sync "$FILE" "$tmp" &&
    mv "$tmp" "$note" &&
    sync -f "$note"
}

make_it() {
  local value tmp
  value=$(openssl rand -hex 32)
  tmp=$(mktemp "$FILE.XXXXXX")
  printf '%s=%s\n' "$VARIABLE" "$value" >"$tmp"
  sync "$tmp"
  mv "$tmp" "$FILE"
  # Its folder may be new too.
  sync -f "$FILE"
}

umask 077
if [ -s "$FILE" ] && [ ! -r "$FILE" ]; then
  echo "The secret \"$NAME\" is in $FILE, and the app may not read it. Nothing was changed."
  exit 1
fi
if ! present; then
  mkdir -p "$(dirname "$FILE")"
  # Two containers of the app may ask at once.
  exec 9<"$(dirname "$FILE")"
  flock 9
  if ! present; then
    if [ -e "$note" ]; then
      when=$(cat "$note" || true)
      on=
      [ -z "$when" ] || on=$(LC_ALL=C date -u -d "$when" '+ on %-d %B %Y' || true)
      echo "Its secret \"$NAME\" is missing. Daedalus made it$on and will not make another, because the old one opens what the app has kept. Bring $FILE back from a copy, and the app starts by itself."
      exit 1
    fi
    make_it
  fi
fi
if [ ! -e "$note" ]; then
  note_it || echo "Not noted that the secret \"$NAME\" was made. It is tried again at the next start."
fi
