# shellcheck shell=bash
# Before an app starts: its variables and files that have a secret in them,
# filled in where only this app's user can read them, in memory. The lines after
# this one say what each is made of. VALUES is the folder, made anew every time,
# and what it prints is for a person: never a value.

value=
secrets=()

text() { value+=$1; }

# A secret by its name: the last line of FILE that sets VARIABLE, as podman
# reads such a file.
secret() {
  local name=$1 file=$2 variable=$3 line found=
  if [ -r "$file" ]; then
    while IFS= read -r line || [ -n "$line" ]; do
      [[ $line != "$variable="* ]] || found=${line#*=}
    done <"$file"
  fi
  if [ -z "$found" ]; then
    echo "The secret \"$name\" is empty or not there, and the app's settings need it. The app was not started."
    exit 1
  fi
  secrets+=("$name" "$found")
  value+=$found
}

variable() {
  printf '%s=%s\n' "$1" "$value" >>"$VALUES/env"
  value='' secrets=()
}

file() {
  local i LC_ALL=C
  for ((i = 0; i < ${#secrets[@]}; i += 2)); do
    if [[ ${secrets[i + 1]} == *[[:cntrl:]\"\'\\]* ]]; then
      echo "The secret \"${secrets[i]}\" has a quote, a backslash or a line break in it, and the app's file \"$1\" cannot hold that. The app was not started."
      exit 1
    fi
  done
  printf '%s' "$value" >"$VALUES/file-$1"
  # The app's own user reads it, through its mount alone.
  chmod 0444 "$VALUES/file-$1"
  value='' secrets=()
}

umask 077
rm -rf -- "$VALUES"
mkdir "$VALUES"
