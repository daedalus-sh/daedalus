#!/usr/bin/env bash
# An installed agent and the next release: the released 0.46.0 finds this tree
# as a release called 0.6, installs it by itself and stays on it; and where that
# release keeps dying, 0.46.0 comes back by itself and leaves it alone.
#
# 0.46.0 is its own source, from its tag. Both are built with a throwaway key,
# a feed on loopback, and two waits shortened (the first look, the time a new
# version has to prove itself); this tree also with the name 0.6. The feed is
# written by release.sh, which writes the real one. A loop stands in for
# systemd's Restart=always.
#
# Needs podman, the tag in this clone, and the network for the image and
# crates. Prints E2E_OK.
#
# Usage: agent/e2e-update.sh
#   E2E_CARGO, E2E_TARGET: cargo's home and target folders to use again
#   E2E_RUST_IMAGE: another image with rust in it
#   E2E_FROM: another released tag to start from
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
from="${E2E_FROM:-agent-v0.46.0}"
cargo="${E2E_CARGO:-/tmp/agent-cargo}"
target="${E2E_TARGET:-/tmp/e2e-update-target}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$cargo" "$target" "$work"/{old,new}

git -C "$root" archive "$from" | tar -x -C "$work/old"
# The files as they are here, committed or not.
git -C "$root" ls-files -z | tar -C "$root" --null --files-from=- -c | tar -x -C "$work/new"

podman run --rm --memory=10g --cpus=5 \
  -v "$work":/w -v "$cargo":/cargo -v "$target":/t \
  -e CARGO_HOME=/cargo -e FROM="${from#agent-v}" -w /w \
  "${E2E_RUST_IMAGE:-docker.io/library/rust:1.95.0-bookworm}" \
  bash /w/new/agent/e2e-update-inside.sh
