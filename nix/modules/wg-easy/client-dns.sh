#!/bin/sh
# Runs inside wg-easy after its wg-quick setup. Preserve existing PostUp rules.
set -eu
gateway=$1
resolver=$2
ready() {
  ip -4 -o addr show dev wg0 2>/dev/null | awk -v ip="$gateway" '
    $3 == "inet" { split($4, a, "/"); if (a[1] == ip) found=1 }
    END { exit !found }' && ! pgrep -f '^([^ ]*/)?(ba)?sh [^ ]*wg-quick up ' >/dev/null
}
for _ in $(seq 1 60); do
  ready && break
  sleep 1
done
ready || { echo "wg0 client DNS address not ready" >&2; exit 1; }

dns_rule() {
  iptables-nft -t nat "$1" PREROUTING -d "$gateway/32" -i wg0 -p "$2" -m "$2" --dport 53 -j DNAT --to-destination "$resolver:53"
}

# Check both protocols before adding either. Reject conflicting explicit
# mappings rather than appending an unreachable rule behind one.
for proto in udp tcp; do
  rules=$(iptables-nft -t nat -S PREROUTING)
  count=$(printf '%s\n' "$rules" | awk -v dst="$gateway/32" -v proto="$proto" '
    $1 == "-A" && $2 == "PREROUTING" {
      d=i=p=port=""
      for (n=3; n<NF; n++) {
        if ($n=="-d") d=$(n+1)
        if ($n=="-i") i=$(n+1)
        if ($n=="-p") p=$(n+1)
        if ($n=="--dport") port=$(n+1)
      }
      if (d==dst && i=="wg0" && p==proto && port=="53") matches++
    }
    END { print matches+0 }')
  if [ "$count" != 0 ]; then
    if [ "$count" != 1 ] || ! dns_rule -C "$proto"; then
      echo "conflicting wg0 DNS rule for $proto" >&2
      exit 1
    fi
  fi
done
for proto in udp tcp; do
  dns_rule -C "$proto" 2>/dev/null || dns_rule -A "$proto"
  dns_rule -C "$proto"
done
