#!/usr/bin/env bash
# All native build dependencies come from Ubuntu. Hosted runners also
# register unrelated vendor repositories that can fail the entire update.
set -euo pipefail
sources=/etc/apt/sources.list.d/ubuntu.sources
if [[ ! -s $sources ]]; then
  sources=/etc/apt/sources.list
fi
test -s "$sources"
options=(-o "Dir::Etc::sourcelist=$sources" -o Dir::Etc::sourceparts=- -o Acquire::Retries=3)
# A mirror can hold a download open for ever: three tries, five minutes each.
fetch() {
  local try
  for try in 1 2 3; do
    if sudo timeout --kill-after=10 300 apt-get "${options[@]}" "$@"; then return; fi
    echo "apt-get $1: try $try did not finish" >&2
  done
  return 1
}
fetch update -qq
fetch install -y -qq --no-install-recommends --download-only "$@"
sudo apt-get "${options[@]}" install -y -qq --no-install-recommends "$@"
