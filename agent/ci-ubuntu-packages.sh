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
sudo apt-get "${options[@]}" update -qq
sudo apt-get "${options[@]}" install -y -qq --no-install-recommends "$@"
