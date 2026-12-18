#!/usr/bin/env bash
# image-context.sh <context> <out> [<id>=<page dir>]...
#
# The control plane's image context with the module pages in it (D19, wave
# 6.6.3): <context> (the engine files the Dockerfile reads) copied to <out>,
# and each module's page/ folder copied to app/src/module-pages/<id>/, where
# the UI build finds it (app/scripts/module-pages.mjs, app/src/lib/modules/
# pages.ts). Run at build time by daedalus.nix, never on the box.
set -euo pipefail

context=$1
out=$2
shift 2

cp -r --no-preserve=mode "$context" "$out"
pages="$out/app/src/module-pages"
rm -rf "$pages"
mkdir -p "$pages"
for pair in "$@"; do
  id=${pair%%=*}
  dir=${pair#*=}
  case $id in
    '' | *[!a-z0-9-]*)
      echo "image-context: bad module id: $id" >&2
      exit 1
      ;;
  esac
  cp -r --no-preserve=mode "$dir" "$pages/$id"
done
