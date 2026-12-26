#!/bin/sh
# The agent's gate, from a Linux box without Rust on it: fmt, clippy for
# Linux, Windows and macOS (each with the controller and without it), the tests
# (the controller's with them), the desktop app on Linux (app/; CI has its
# Windows and macOS builds), and the static musl service, in a throwaway
# rust container. The shared crate (core/) is a member of the workspace, so
# every step covers it too. `fmt` and `all` run `cargo fmt`, which rewrites the tree;
# every mode ends with `cargo fmt --check`. Prints "GATE OK" only when every
# part passed; exits non-zero otherwise.
# Usage: agent/gate.sh [fmt|check|test|musl|gen|all]   (default all)
#
# The app's TypeScript wire types are generated from the Rust (src/ts.rs)
# into ui/src/host/controller/generated/, which is mounted into the
# container: the tests FAIL when the files there are not what the Rust
# generates now (a type changed and the app's copy did not). `gen` writes
# them — then the tests run over what it wrote — and prints what changed
# against git; commit them with the Rust change.
# The browser's functions (ui/src/server/) and the phone's names are written
# and checked the same way, from the action declarations
# (controller-core/tests/generated.rs).
# AGENT_GEN_DIR names another directory for them — a staged copy, while a
# save under ui/ would be a live deploy (the dev server serves it): the gate
# then checks and `gen` writes that copy, and the app's is left alone.
#
# Every mode also brings session-host/interop/Cargo.lock to this crate's
# version (the session host is mounted beside the agent for it): the interop
# test builds the agent by path, --locked, so a bump that leaves that lock
# behind fails the session host's CI. It says when it changed the lock;
# commit it with the bump.
#
# The integrations are folders of the catalog (nix/modules/<id>/), so nix/ is
# mounted beside the agent, for `fmt` and `gen` to write.
#
# The edge crate compiles the feed catalogue in from ui/src (feed/catalog.rs),
# so ui/ is mounted read-only beside the agent.
#
# The app links WebKitGTK, so the container gets its development packages
# (cached in /tmp/agent-apt between runs), and musl-tools for the static
# build. It is checked without its pages (app/build.rs).
#
# The macOS check builds C: the WireGuard tunnel's boringtun uses ring,
# whose build compiles C and assembly for the target, and Debian has no
# compiler for Apple's. zig does (`zig cc -target aarch64-macos`, with the
# libc headers it ships): downloaded once into the cargo cache, pinned by
# its SHA-256, and handed to ring's build through a two-line wrapper that
# drops the flags cc-rs adds for Apple's clang (`-arch`,
# `-mmacosx-version-min`). The shared crate (core/) is checked for iOS the
# same way, since the iOS app's library builds it (ios/core, whose own gate
# checks that library and the simulator target). Windows has no tunnel, but
# the direct line's QUIC (core/src/net/line.rs, iroh) uses ring there too, so
# the same zig stands in for its C compiler. The link's own crypto stays pure
# Rust everywhere; `check` fails when aws-lc, the C library that needs cmake
# and an assembler, is in the Windows tree.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
what="${1:-all}"
app_gen="$here/../ui/src/host/controller/generated"
swift=Packages/DaedalusKit/Sources/DaedalusFeature/Core
gen="${AGENT_GEN_DIR:-$app_gen}"
# The build directory is keyed by the state of the tree it builds: HEAD,
# the uncommitted diff and every untracked file under the paths the crates
# read. Agents sharing this checkout in different states never reuse each
# other's artifacts, and a gate run on an unchanged tree reuses its own.
# AGENT_TARGET_DIR names another. Each is tens of GB: beyond the three
# most recently used, one untouched for three hours (no run still in it) goes.
root="$here/.."
if [ -z "${AGENT_TARGET_DIR:-}" ]; then
  key=$(cd "$root" && {
    git rev-parse HEAD
    git diff HEAD --binary -- agent nix session-host ui/src
    git ls-files -o --exclude-standard -z -- agent nix session-host ui/src | xargs -0r sha256sum
  } | sha256sum | cut -c1-16)
  AGENT_TARGET_DIR=/tmp/agent-targets/$key
  # Only prune this gate's hexadecimal cache directories. Do not follow links.
  find /tmp/agent-targets -mindepth 1 -maxdepth 1 -type d -regextype posix-extended \
    -regex '/tmp/agent-targets/[0-9a-f]{16}' -printf '%T@ %p\n' 2>/dev/null |
    sort -nr | tail -n +4 | cut -d' ' -f2 | while read -r old; do
    if [ -n "$(find "$old" -maxdepth 0 -mmin +180)" ]; then rm -rf "$old"; fi
  done
fi
mkdir -p /tmp/agent-apt /tmp/agent-cargo "$AGENT_TARGET_DIR" "$gen"
touch "$AGENT_TARGET_DIR"
echo "--- target $AGENT_TARGET_DIR"
set +e
podman run --rm -v "$here":/w/agent -v "$here/../nix":/w/nix -v "$here/../session-host":/w/session-host -w /w/agent \
  -v "$here/../ui":/w/ui:ro -v "$here/../example-host":/w/example-host:ro \
  -v "$here/../ui/src/server":/w/ui/src/server -v "$here/../ios/$swift":"/w/ios/$swift" \
  -v /tmp/agent-cargo:/tmp/agent-cargo -v "$AGENT_TARGET_DIR":/tmp/agent-target \
  -v /tmp/agent-apt:/var/cache/apt/archives \
  -v "$gen":/gen -e DAEDALUS_TS_DIR=/gen \
  -e CARGO_HOME=/tmp/agent-cargo -e CARGO_TARGET_DIR=/tmp/agent-target \
  docker.io/library/rust:1.95.0-bookworm bash -c '
    set -u
    rm -f /etc/apt/apt.conf.d/docker-clean
    apt-get update -qq >/dev/null 2>&1
    apt-get install -y -qq --no-install-recommends \
      libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev musl-tools file >/dev/null 2>&1 \
      || { echo "apt-get install failed"; exit 1; }
    rustup target add x86_64-pc-windows-gnu aarch64-apple-darwin x86_64-unknown-linux-musl aarch64-apple-ios >/dev/null 2>&1
    rustup component add clippy rustfmt >/dev/null 2>&1
    # session-host/interop builds this crate by path and pins its version in
    # its own Cargo.lock: a version bump here leaves that lock stale and its
    # --locked CI red. Rewritten on every run, online: offline, cargo settles
    # the dependencies of this crate on whatever the cache holds, and a cold
    # cache (a fresh /tmp) quietly downgrades them in that lock.
    echo "--- session-host/interop/Cargo.lock follows the version"
    cargo update -q -p daedalus-agent --manifest-path ../session-host/interop/Cargo.toml \
      || { echo "cargo update of session-host/interop failed"; exit 1; }
    what="'"$what"'"
    failed=0
    if [ "$what" = fmt ] || [ "$what" = all ]; then cargo fmt --all; fi
    if [ "$what" = gen ]; then
      echo "--- generating what the clients take from the declarations"
      if ! DAEDALUS_TS_WRITE=1 cargo test -p daedalus-controller-core --test generated > /tmp/gen.log 2>&1; then
        failed=1
        grep -E "^(error|warning)|panicked" -A12 /tmp/gen.log | head -60
      fi
      echo "--- generating the app'"'"'s wire types"
      if ! DAEDALUS_TS_WRITE=1 cargo test --lib --features controller ts:: > /tmp/gen.log 2>&1; then
        failed=1
        grep -E "^(error|warning)|panicked" -A12 /tmp/gen.log | head -60
      fi
    fi
    if [ "$what" = check ] || [ "$what" = all ]; then
      # zig: the C compiler for ring on the macOS target (see the header).
      zig_version=0.14.1
      zig_sha256=24aeeec8af16c381934a6cd7d95c807a8cb2cf7df9fa40d359aa884195c4716c
      zig_dir="$CARGO_HOME/zig-$zig_version"
      if [ ! -x "$zig_dir/zig" ]; then
        curl -fsSL -o /tmp/zig.tar.xz "https://ziglang.org/download/$zig_version/zig-x86_64-linux-$zig_version.tar.xz" \
          || { echo "downloading zig failed"; exit 1; }
        echo "$zig_sha256  /tmp/zig.tar.xz" | sha256sum -c --quiet \
          || { echo "zig $zig_version does not match its pinned SHA-256"; exit 1; }
        mkdir -p "$zig_dir" && tar -xJf /tmp/zig.tar.xz -C "$zig_dir" --strip-components=1
      fi
      export ZIG_GLOBAL_CACHE_DIR="$CARGO_HOME/zig-cache"
      printf "%s\n" "#!/bin/bash" "out=(); skip=0" \
        "for a in \"\$@\"; do if [ \$skip = 1 ]; then skip=0; continue; fi" \
        "  case \"\$a\" in -arch) skip=1;; -mmacosx-version-min=*|--target=*) ;; *) out+=(\"\$a\");; esac; done" \
        "exec $zig_dir/zig cc -target aarch64-macos \"\${out[@]}\"" > /usr/local/bin/zcc-aarch64-macos
      printf "%s\n" "#!/bin/sh" "exec $zig_dir/zig ar \"\$@\"" > /usr/local/bin/zar
      printf "%s\n" "#!/bin/bash" "out=()" \
        "for a in \"\$@\"; do case \"\$a\" in --target=*|-m64) ;; *) out+=(\"\$a\");; esac; done" \
        "exec $zig_dir/zig cc -target x86_64-windows-gnu \"\${out[@]}\"" > /usr/local/bin/zcc-x86_64-windows
      chmod 755 /usr/local/bin/zcc-aarch64-macos /usr/local/bin/zcc-x86_64-windows /usr/local/bin/zar
      export CC_aarch64_apple_darwin=/usr/local/bin/zcc-aarch64-macos AR_aarch64_apple_darwin=/usr/local/bin/zar
      export CC_x86_64_pc_windows_gnu=/usr/local/bin/zcc-x86_64-windows AR_x86_64_pc_windows_gnu=/usr/local/bin/zar
      for t in "--features controller" "" "-p daedalus-app" "--target x86_64-pc-windows-gnu" "--target aarch64-apple-darwin" \
          "--features controller --target x86_64-pc-windows-gnu" "--features controller --target aarch64-apple-darwin"; do
        echo "--- clippy $t"
        if ! cargo clippy $t --all-targets -- -D warnings > /tmp/clippy.log 2>&1; then
          failed=1
          grep -E "^(warning|error)" -A12 /tmp/clippy.log | grep -v "resource not embedded" | head -80
        fi
      done
      # The shared crate for iOS (see the header): the same zig, with its
      # macOS headers for the few libc ones ring includes, and a directory
      # for the SDK cc-rs would otherwise ask xcrun for.
      printf "%s\n" "#!/bin/bash" "out=(); skip=0" \
        "for a in \"\$@\"; do if [ \$skip = 1 ]; then skip=0; continue; fi" \
        "  case \"\$a\" in -arch|-isysroot) skip=1;; -mios-version-min=*|-miphoneos-version-min=*|-mtargetos=*|--target=*) ;; *) out+=(\"\$a\");; esac; done" \
        "exec $zig_dir/zig cc -target aarch64-ios -isystem $zig_dir/lib/libc/include/any-macos-any \"\${out[@]}\"" > /usr/local/bin/zcc-aarch64-ios
      chmod 755 /usr/local/bin/zcc-aarch64-ios
      mkdir -p /tmp/ios-sdk
      echo "--- clippy -p daedalus-core --target aarch64-apple-ios"
      if ! CC_aarch64_apple_ios=/usr/local/bin/zcc-aarch64-ios AR_aarch64_apple_ios=/usr/local/bin/zar SDKROOT=/tmp/ios-sdk \
          cargo clippy -p daedalus-core --lib --target aarch64-apple-ios -- -D warnings > /tmp/clippy.log 2>&1; then
        failed=1
        grep -E "^(warning|error)" -A12 /tmp/clippy.log | head -80
      fi
      echo "--- no aws-lc on Windows"
      if cargo tree --target x86_64-pc-windows-gnu -e normal,build --prefix none > /tmp/tree.log 2>&1 \
          && ! grep -Eq "^(aws-lc-rs|aws-lc-sys) " /tmp/tree.log; then
        echo "none"
      else
        failed=1
        grep -E "^(aws-lc-rs|aws-lc-sys) |error" /tmp/tree.log | sort -u | head -5
      fi
    fi
    if [ "$what" = test ] || [ "$what" = gen ] || [ "$what" = all ]; then
      if ! cargo test --features controller > /tmp/test.log 2>&1; then failed=1; fi
      if ! cargo test -p daedalus-app >> /tmp/test.log 2>&1; then failed=1; fi
      grep -E "test result|FAILED|panicked" /tmp/test.log
      grep -A8 "generated wire types" /tmp/test.log | head -40
    fi
    if [ "$what" = musl ] || [ "$what" = all ]; then
      echo "--- static service (x86_64-unknown-linux-musl)"
      if cargo build --release --locked --target x86_64-unknown-linux-musl \
          --bin daedalus-agent --features controller > /tmp/musl.log 2>&1; then
        bin=/tmp/agent-target/x86_64-unknown-linux-musl/release/daedalus-agent
        file "$bin"
        ldd "$bin" 2>&1 | head -2
        "$bin" version
      else
        failed=1
        grep -E "^(warning|error)" -A12 /tmp/musl.log | head -60
      fi
    fi
    if ! cargo test --locked -p daedalus-store -p daedalus-people || ! cargo clippy --locked -p daedalus-store -p daedalus-people --all-targets -- -D warnings; then failed=1; fi
    if ! cargo test --locked -p daedalus-deploy || ! cargo clippy --locked -p daedalus-deploy --all-targets -- -D warnings; then failed=1; fi
    if ! cargo test --locked -p daedalus-edge -p daedalus-queries; then failed=1; fi
    if ! sh check-boundaries.sh || ! cargo clippy -p daedalus-edge --locked --all-targets -- -D warnings; then failed=1; fi
    if ! cargo fmt --all --check; then failed=1; fi
    if [ "$failed" = 0 ]; then echo "GATE OK"; else echo "GATE FAILED"; exit 1; fi
  '
status=$?
set -e
if [ "$what" = gen ] && [ "$gen" != "$app_gen" ]; then
  echo "--- the generated types against the app's copy (land them with the Rust change)"
  diff -rq "$app_gen" "$gen" || true
elif [ "$what" = gen ] && command -v git >/dev/null 2>&1; then
  echo "--- the generated types against git (commit them with the Rust change)"
  git -C "$here/.." status --short -- ui/src/host/controller/generated ui/src/server ios
fi
if command -v git >/dev/null 2>&1 && [ -n "$(git -C "$here/.." status --porcelain -- session-host/interop/Cargo.lock)" ]; then
  echo "--- session-host/interop/Cargo.lock changed (commit it with the version bump)"
fi
exit $status
