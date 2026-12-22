#!/usr/bin/env bash
# A phone joining, between two processes over HTTP: the controller's web door
# with a real store, authority and witness (the ignored test
# `e2e_with_the_phones_library`), and the phone's library through its C
# interface (ios/core/examples/join.rs). The code, the digits compared, the
# approval with a password, the signed invitation, then what the phone's own
# token may do as "look", as "act" and once revoked.
#
# Stand-ins: the VPN provider (e2e-tunnel.sh has the real one) and plain HTTP
# on loopback for Traefik's TLS.
#
# Needs podman and the network for the image and crates. Prints E2E_OK.
#
# Usage: agent/e2e-join.sh
#   E2E_CARGO, E2E_TARGET: cargo's home and target folders to use again
#   E2E_RUST_IMAGE: another image with rust in it
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cargo="${E2E_CARGO:-/tmp/agent-cargo}"
target="${E2E_TARGET:-/tmp/e2e-join-target}"
mkdir -p "$cargo" "$target"

podman run --rm --memory=8g --cpus=4 \
  -v "$root":/w -v "$cargo":/cargo -v "$target":/t \
  -e CARGO_HOME=/cargo -w /w \
  "${E2E_RUST_IMAGE:-docker.io/library/rust:1.95.0-bookworm}" bash -euc '
    # The parts rust-toolchain.toml names first: the two builds below would race for them.
    (cd agent && rustup toolchain install --no-self-update)
    (cd ios/core && CARGO_TARGET_DIR=/t/ios cargo build --locked --example join) &
    phone=$!
    cd agent
    export CARGO_TARGET_DIR=/t/agent
    features="--features controller"
    cargo test --locked $features --lib --no-run
    wait "$phone"
    export E2E_JOIN="$(mktemp -d)"
    cargo test --locked $features --lib -- --ignored --nocapture e2e_with_the_phones_library &
    box=$!
    for _ in $(seq 300); do [ -e "$E2E_JOIN/code" ] && break; sleep 0.1; done
    /t/ios/debug/examples/join "$E2E_JOIN"
    wait "$box"
    echo E2E_OK
  '
