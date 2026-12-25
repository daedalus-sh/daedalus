#!/usr/bin/env bash
# Two computers join by a code and then talk, each alone in a network behind
# its own router, with the meeting server (agent/meet) in a third that plays
# the internet. Nothing leaves this computer: every network is internal.
#
#   easy   ordinary routers: the line must become direct
#   hard   routers that give every connection a new port: it must stay on the
#          relay, and work
#   closed routers that drop all UDP: the same, over TCP alone
#   moves  routers that drop UDP, then let it through, then drop it again: the
#          same line goes from the relay to direct and back, and loses nothing
#
# Needs podman, and the network for the image and the crates. Prints E2E_OK.
#
# Usage: agent/e2e-meet.sh [easy|hard|closed|moves ...]
#   E2E_CARGO, E2E_TARGET: cargo's home and target folders to use again
#   E2E_NET: the second number of the networks, 10.<it>.*, and the three after it
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cargo="${E2E_CARGO:-/tmp/agent-cargo}"
target="${E2E_TARGET:-/tmp/e2e-meet-target}"
first="${E2E_NET:-221}"
image=localhost/e2e-meet
name=meet.example.org
mkdir -p "$cargo" "$target"
[ $# -gt 0 ] || set -- easy hard closed moves

podman build -q -t "$image" - >/dev/null <<'F'
FROM docker.io/library/rust:1.95.0-bookworm
RUN apt-get update -qq && apt-get install -y -qq nftables iproute2 >/dev/null
F
podman run --rm --memory=10g --cpus=5 \
  -v "$root":/w -v "$cargo":/cargo -v "$target":/t \
  -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/t -w /w/agent \
  "$image" cargo build --locked -q -p meet --bin meet --example two

one() {
  # Not local: the cleanup at the end of this subshell reads them.
  p="e2e-meet-$1"
  local kind=$1 n=$2 path=relay
  local net="10.$n.0"
  [ "$kind" = easy ] && path=direct
  [ "$kind" = moves ] && path=moves
  dir=$(mktemp -d "$target/run.XXXXXX")
  drop() {
    podman rm -f -t0 "$p"-{server,ra,rb,a,b} >/dev/null 2>&1 || :
    podman network rm "$p"-{net,a,b} >/dev/null 2>&1 || :
  }
  # The folder is this run's own (mktemp above).
  trap 'drop; rm -rf "$dir"' EXIT
  drop
  podman network create --internal --subnet "$net.0/24" "$p-net" >/dev/null
  podman network create --internal --subnet "10.$n.1.0/24" "$p-a" >/dev/null
  podman network create --internal --subnet "10.$n.2.0/24" "$p-b" >/dev/null
  podman run --rm -v "$target":/t -v "$dir":/d "$image" /t/debug/examples/two prepare /d $name
  podman run -d --name "$p-server" --network "$p-net:ip=$net.10" \
    -v "$target":/t:ro -v "$dir":/d:ro "$image" /t/debug/meet /d/config.json >/dev/null

  # A router: hides its network behind its own address, lets answers in and
  # nothing else, 15 ms away from the internet.
  local side i h how=masquerade udp=""
  [ "$kind" = hard ] && how="masquerade random,fully-random"
  # `u` is empty, or holds the drop.
  case "$kind" in closed | moves) udp="ip protocol udp drop;" ;; esac
  for side in a:1:11 b:2:12; do
    IFS=: read -r side i h <<<"$side"
    podman run -d --name "$p-r$side" --cap-add NET_ADMIN --sysctl net.ipv4.ip_forward=1 \
      --network "$p-net:ip=$net.$h" --network "$p-$side:ip=10.$n.$i.2" "$image" sh -ec "
        nft -f - <<N
        table ip r {
          chain u { $udp }
          chain f { type filter hook forward priority 0; policy drop; jump u
            ct state established,related accept; ip saddr 10.$n.$i.0/24 accept; }
          chain i { type filter hook input priority 0; policy accept;
            ip saddr $net.0/24 ip protocol udp drop; }
          chain p { type nat hook postrouting priority 100;
            ip saddr 10.$n.$i.0/24 ip daddr $net.0/24 $how; }
        }
N
        tc qdisc add dev \$(ip -o -4 a | awk '/$net\\./{print \$2}') root netem delay 15ms
        echo ready; exec sleep 300" >/dev/null
  done
  for side in a b; do
    for _ in $(seq 50); do podman logs "$p-r$side" 2>&1 | grep -q ready && break; sleep 0.1; done
    podman logs "$p-r$side" 2>&1 | grep -q ready || { echo "$kind: router $side did not start"; podman logs "$p-r$side"; return 1; }
  done
  for side in "a:1:invite /d $name" "b:2:join /d $name $path"; do
    IFS=: read -r side i h <<<"$side"
    podman run -d --name "$p-$side" --cap-add NET_ADMIN --add-host "$name:$net.10" \
      --network "$p-$side:ip=10.$n.$i.5" -v "$target":/t:ro -v "$dir":/d "$image" \
      sh -ec "ip route replace default via 10.$n.$i.2; exec /t/debug/examples/two $h" >/dev/null
  done
  # The two really are apart: one's private address does not answer the other.
  if podman exec "$p-a" timeout 2 bash -c "echo >/dev/tcp/10.$n.2.5/1" 2>&1 | grep -q refused; then
    echo "$kind: the two networks are not apart"; return 1
  fi
  if [ "$kind" = moves ]; then
    # The joiner says which way it goes, and waits for the next.
    says() {
      for _ in $(seq 900); do podman logs "$p-b" 2>&1 | grep -qx "$1" && return; sleep 0.1; done
      echo "moves: never '$1'"
    }
    says "on relay"
    for side in a b; do podman exec "$p-r$side" nft flush chain ip r u; done
    says "then direct"
    for side in a b; do podman exec "$p-r$side" nft add rule ip r u ip protocol udp drop; done
  fi
  local ok=0
  timeout 90 podman wait "$p-b" "$p-a" >/dev/null || :
  for side in a b; do podman logs "$p-$side" 2>&1 | sed "s/^/$kind $side  /"; done
  podman logs "$p-a" 2>&1 | grep -q '^INVITER_OK' && podman logs "$p-b" 2>&1 | grep -q "^JOINER_OK $path" && ok=1
  [ $ok = 1 ] || { podman logs "$p-server" 2>&1 | tail -20; echo "$kind: FAILED"; return 1; }
}

runs=()
for kind in "$@"; do
  (one "$kind" "$first") &
  runs+=($!)
  first=$((first + 1))
done
for run in "${runs[@]}"; do wait "$run"; done
echo E2E_OK
