# shellcheck shell=bash
# The intercept CA, and the trust bundle its tenants read. Parameters, from
# the wrapper in stacks/intercept/intercept.nix: CA_DIR, OWNER, GROUP, CN,
# TRUST_DIR, SYSTEM_BUNDLE.
#
# The CA is minted once and never rewritten: rotating it is deleting CA_DIR,
# then restarting intercept-ca, podman-intercept and every tenant (the
# stack's header says so). The bundle is rebuilt on every run, so it always
# carries the current system roots plus this CA.

CA="$CA_DIR/mitmproxy-ca.pem"
CERT="$CA_DIR/mitmproxy-ca-cert.pem"

install -d -m 0700 -o "$OWNER" -g "$GROUP" "$CA_DIR"

if [ ! -s "$CA" ]; then
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  umask 077
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
    -keyout "$work/key.pem" -out "$work/cert.pem" \
    -subj "/CN=$CN/O=daedalus intercept" \
    -addext "basicConstraints=critical,CA:TRUE" \
    -addext "keyUsage=critical,keyCertSign,cRLSign" \
    -addext "subjectKeyIdentifier=hash" 2>/dev/null
  # mitmproxy reads its CA as key + certificate in one PEM.
  cat "$work/key.pem" "$work/cert.pem" >"$work/ca.pem"
  install -m 0600 -o "$OWNER" -g "$GROUP" "$work/ca.pem" "$CA"
  install -m 0644 -o "$OWNER" -g "$GROUP" "$work/cert.pem" "$CERT"
  echo "minted a new intercept CA in $CA_DIR"
fi

install -d -m 0755 "$TRUST_DIR"
tmp=$(mktemp "$TRUST_DIR/.bundle.XXXXXX")
cat "$SYSTEM_BUNDLE" "$CERT" >"$tmp"
chmod 0644 "$tmp"
mv "$tmp" "$TRUST_DIR/ca-bundle.crt"
install -m 0644 "$CERT" "$TRUST_DIR/ca.crt"
