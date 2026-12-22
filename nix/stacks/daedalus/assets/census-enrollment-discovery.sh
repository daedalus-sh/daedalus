# shellcheck shell=bash
# census-enrollment-discovery — the enrollment service is really announced:
# the resolver's own answer, and Avahi asked over its D-Bus browser. A healthy
# process alone does not prove publication.
# Set ahead: SERVICE, PORT, HOST, DOMAIN, INTERFACE.

srv=$(dig +time=1 +tries=1 +short @127.0.0.1 SRV "$SERVICE.$DOMAIN.") || srv=
if ! awk -v host="$HOST." -v port="$PORT" '
  NR == 1 && NF == 4 && $3 == port && $4 == host { matched=1 }
  END { exit !(matched && NR == 1) }
' <<<"$srv"; then
  printf 'enrollment-srv\tWrong or missing HTTPS enrollment record\n'
  exit 1
fi
if ! timeout 6 avahi-browse -pt -d local "$SERVICE" |
  grep -Fx "+;$INTERFACE;IPv4;Daedalus;$SERVICE;local" >/dev/null; then
  printf 'enrollment-mdns\tAvahi does not report the LAN enrollment announcement\n'
  exit 1
fi
