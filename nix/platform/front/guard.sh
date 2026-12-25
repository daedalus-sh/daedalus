# daedalus-front-guard on UID PORT... | off
# A port on the loopback is open to every user of the computer. Only UID, whose
# program carries the visits, may dial these.
CHAIN=daedalus-front

off() {
  local rule
  iptables -w -S OUTPUT | { grep -- " -j $CHAIN\$" || true; } | while read -r rule; do
    # shellcheck disable=SC2086 # the words of a rule
    iptables -w -D OUTPUT ${rule#-A OUTPUT }
  done
  iptables -w -F "$CHAIN" 2>/dev/null || true
  iptables -w -X "$CHAIN" 2>/dev/null || true
}

off
[ "$1" = on ] || exit 0
uid=$2
shift 2
iptables -w -N "$CHAIN"
iptables -w -A "$CHAIN" -m owner --uid-owner "$uid" -j RETURN
iptables -w -A "$CHAIN" -p tcp -j REJECT --reject-with tcp-reset
for port in "$@"; do
  iptables -w -I OUTPUT -d 127.0.0.0/8 -p tcp --dport "$port" -j "$CHAIN"
done
