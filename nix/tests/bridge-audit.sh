#!/usr/bin/env bash
set -euo pipefail
echo '{"a":{"internal":true,"subnet":"192.0.2.0/24","members":["reader"]}}' >wanted
echo '[{"name":"a","driver":"bridge","internal":true,"dns_enabled":true,"subnets":[{"subnet":"192.0.2.0/24"}],"containers":{"id":{"name":"reader"}}}]' >live
report() { jq "$2" live | jq --slurpfile desired wanted --argjson pre "$1" -f "$audit"; }
report false '.' | jq -e '.problems == []'
report true '[]' | jq -e '.problems == []'
report false '[]' | jq -e '.problems[0].problem == "missing"'
report true '.[0].internal=false' | jq -e '.problems[0].problem == "settings"'
report true '.[0].subnets=[]' | jq -e '.problems[0].problem == "settings"'
report false '.[0].containers={}' | jq -e '.problems[0].missing == ["reader"]'
report false '.[0].name="old"' | jq -e '.unmanaged[0].bridge == "old"'
