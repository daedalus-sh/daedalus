# What Daedalus is called (agent/names/names.json) against the files that
# cannot read it. places.json says which those are:
#
#   lines     a file and the exact lines it must have, `${key}` being the name.
#             `${release3}` is the release as three numbers, as Apple wants it.
#   mentions  a name and the files that spell it: scripts, workflows, prose.
#             Each must, so a name that changed lists what is left to change.
#   samples   test data. It may spell a name and is never compared.
#
# A file in none of them that spells an address or an identifier is wrong: it
# should read names.json, or be listed. The names of the programs and of the
# app are in too many sentences for that; `where` prints them.
#
#   bash nix/tests/names/check.sh [<engine>]         compare
#   bash nix/tests/names/check.sh [<engine>] where   every place, by name
set -euo pipefail
export LC_ALL=C
cd "${1:-.}"
places=nix/tests/names/places.json
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

jq '. + {release3: (.release | split(".") + ["0", "0"] | .[:3] | join("."))}' \
  agent/names/names.json >"$work/names.json"

# spelled <name> <key>: the files with it as a word of its own, so that
# `…daedalus-agent` is not found in `…daedalus-agent-tray`.
spelled() {
  local status=0
  grep -rIlF --exclude-dir={.git,node_modules,target,dist,.output,.direnv} \
    --exclude={Cargo.lock,pnpm-lock.yaml,flake.lock,LICENSE} -- "$1" . >"$work/files" || status=$?
  [ "$status" -le 1 ] || return "$status"
  while IFS= read -r file; do
    if grep -qP -- "(?<![A-Za-z0-9_.])\Q$1\E(?![A-Za-z0-9_-])" "$file"; then echo "${file#./}"; fi
  done <"$work/files" | grep -vxE 'agent/names/names\.json|ui/src/host/controller/generated/constants\.ts' | sort || true
}

if [ "${2:-}" = where ]; then
  jq -r 'del(.release, .release3) | to_entries[] | [.key, .value] | @tsv' "$work/names.json" |
    while IFS=$'\t' read -r key name; do
      echo "$key: $name"
      spelled "$name" | sed 's/^/  /'
    done
  exit
fi

bad=0
wrong() {
  echo "$1" >&2
  bad=1
}

jq -r --slurpfile names "$work/names.json" '
  $names[0] as $n | .lines | to_entries[] | .key as $file | .value[]
  | [$file, gsub("\\$\\{(?<k>[A-Za-z0-9]+)\\}"; $n[.k] // error("no name \(.k)"))] | @tsv
' "$places" >"$work/lines"
while IFS=$'\t' read -r file line; do
  # Not a pipe: grep stops at the line, and sed's broken pipe would read as "not there".
  if ! grep -qxF -- "$line" < <(sed 's/^[[:space:]]*//' "$file"); then
    wrong "$file: has no line \`$line\` (agent/names/names.json)"
  fi
done <"$work/lines"

for key in repo site meet tap tapRepo macService macApp appleTeam phone; do
  name=$(jq -er --arg k "$key" '.[$k]' "$work/names.json")
  spelled "$name" >"$work/found"
  jq -r --arg k "$key" '.mentions[$k] // [] | .[]' "$places" | sort >"$work/listed"
  jq -r --arg k "$key" '
    (.samples[$k] // [] | .[]), (.lines | to_entries[] | select(any(.value[]; contains("${\($k)}"))) | .key)
  ' "$places" | sort -u >"$work/other"
  while IFS= read -r file; do
    wrong "$file: does not say $name, the $key in agent/names/names.json"
  done < <(comm -23 "$work/listed" "$work/found")
  while IFS= read -r file; do
    wrong "$file: spells $name. Read \`$key\` from agent/names/names.json, or list the file in $places"
  done < <(comm -13 <(sort -u "$work/listed" "$work/other") "$work/found")
done
exit "$bad"
