#!/bin/sh
# Build the interface (ui/) and put it where DaedalusKit carries it in the
# app. On a Mac with Node and pnpm; runnable from any directory. CI builds it
# on Linux instead and hands it to the Mac (.github/workflows/ios.yml).
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
out="$here/../Packages/DaedalusKit/Sources/DaedalusFeature/Screens"

cd "$here/../../ui"
pnpm install --frozen-lockfile
pnpm pages
pnpm build
rm -rf "$out"
cp -R dist/controller "$out"
echo "built $out"
