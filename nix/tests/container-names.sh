#!/usr/bin/env bash
# No file of the catalog names a container of another app: one that is needed
# is a role in `needs`, and code reads who does it from `fleet.offers`.
#
#   container-names.sh <catalog> <owners.json>
#
# owners.json: container -> the module that runs it. Looked for are addresses
# (`//name:`, `name:8080`), units (`podman-name`), and the container as a key
# or a value in module.json and in the options that take one. Comments,
# READMEs and the text of alerts are for people. `owner` in module.json is an
# app's ID, and a face's `probes` are web addresses.
set -euo pipefail
cd "$1"
owners=$2
found=$(mktemp)

containers=$(jq -r 'keys | sort_by(-length) | map(gsub("\\."; "\\.")) | join("|")' "$owners")
start='(^|[^A-Za-z0-9_./-])'
end='([^A-Za-z0-9_-]|$)'
patterns=(
  "//($containers)([:/\"]|\$)"
  "$start($containers):[0-9]{2,5}([^0-9]|\$)"
  "podman-($containers)$end"
  "(networkRuns|networkPlan|oci-containers\\.containers)\\.\"?($containers)\"?$end"
  "app = \"($containers)\""
)
# In a list of the code, one to a line. The proxy's name is also its network's.
listed="^[[:space:]]*\"(${containers//|traefik/})\"\$"
{
  for pattern in "${patterns[@]}"; do
    grep -rnoE --exclude='README.md' --exclude='*.test.*' --exclude='module.json' \
      -- "^[^#]*$pattern" . || true
  done
  grep -rnoE --include='*.nix' -- "$listed" . || true
} | grep -vE '^[^:]+:[0-9]+:[[:space:]]*(//|\*|--|/\*|description:|summary:)' |
  while IFS=: read -r file line text; do
    app=${file#./} app=${app%%/*}
    text=${text%"${text##*[![:space:]]}"}
    while read -r name; do
      [ "$(jq -r --arg c "$name" '.[$c] // empty' "$owners")" = "$app" ] ||
        echo "$app: ${file#./}:$line names $name"
    done < <(grep -oE "(//|podman-|$start|\\.\"?|\")($containers)$end" <<<"${text##*[[:space:]]}" |
      grep -oE "($containers)" || true)
  done | sort -u >>"$found"

for file in */module.json; do
  jq -r --slurpfile owners "$owners" --arg app "${file%/module.json}" '
    $owners[0] as $of
    | def other: . as $c | $of[$c] != null and $of[$c] != $app;
      def words: if type == "object" then to_entries[] | .key, (select(.key != "owner") | .value | words)
        elif type == "array" then .[] | words else . end;
      def address: (capture("//(?<c>[a-z0-9-]+)[:/]") // capture("^(?<c>[a-z0-9-]+):[0-9]+") // empty) | .c;
      # A variable may hold any word (`searxng` as a kind of search).
      ([(.runs // {} | map_values(del(.environment))), .resources, .native, .provides, .services, .scrape, .calls, .clients
        | select(. != null) | words | strings | ., address]
        + [.runs[]?.environment // {} | .[] | strings | address]
        | map(select(other)) | unique[] | "\($app): module.json names \(.)"),
      (.needs // {} | to_entries[] | select(.value.module)
        | "\($app): needs.\(.key) names the app \(.value.module), not what it does")
  ' "$file"
  # Code reads only what the app says it needs.
  app=${file%/module.json}
  { grep -rhoE --include='*.nix' '\boffers(\.| \? )[a-z][a-z-]+' "$app" || true; } |
    sed -E 's/^offers(\.| \? )//' | sort -u | while read -r role; do
    jq -r --arg app "$app" --arg role "$role" \
      'if any(.needs[]?; .role == $role) then empty else "\($app): reads offers.\($role) and has no such need" end' "$file"
  done
done >>"$found"

if [ -s "$found" ]; then
  cat "$found"
  exit 1
fi
