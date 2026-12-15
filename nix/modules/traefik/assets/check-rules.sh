#!/usr/bin/env bash
# Validate the built set before it reaches the watched directory. Traefik
# keeps its last usable config if even one YAML document cannot be parsed.
set -euo pipefail
for file in "$1"/*.yml; do
  # One boolean per document. Require exactly one non-empty mapping.
  if ! result=$(yq eval --no-doc '
    (tag == "!!map") and (length > 0) and
    ([.. | select(tag == "!!map") | ((keys | length) == (keys | unique | length))] | all)
  ' "$file") || [[ "$result" != true ]]; then
    echo "Expected one non-empty Traefik mapping with unique keys in ${file##*/}" >&2
    exit 1
  fi
done
