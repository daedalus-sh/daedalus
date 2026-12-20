# shellcheck shell=bash
# The container's entrypoint — the body of proton-bridge-entrypoint, wrapped
# by writeShellApplication in stacks/proton-bridge/proton-bridge.nix (which
# prepends `set -euo pipefail` and puts Bridge, pass, gnupg and
# docker-credential-pass on PATH).
#
# Parameters (from the wrapper): STATE — the persistent bind mount; SCRATCH —
# a directory on the container's tmpfs for everything that must die with it;
# STATUS_FILE and BRIDGE_PLATFORM, handed on to bridge-supervisor. From the
# environment: BRIDGE_VAULT_KEY (env.sops). Argument: `run` (the service,
# Bridge under its supervisor; the default) or `cli` (the shell
# proton-bridge-cli opens).
#
# Fails closed. Bridge does not stop when its keychain lets it down: with no
# keychain it runs a vault keyed by sha256(""), and with the item missing it
# mints a new key and wipes the vault. So every step below is checked before
# Bridge starts, and Bridge never starts without the key in place.

mode=${1:-run}
fail() {
  echo "proton-bridge: $1" >&2
  exit 1
}

case $mode in
run | cli) ;;
*) fail "unknown mode '$mode' (run|cli)" ;;
esac

[ -n "${BRIDGE_VAULT_KEY-}" ] || fail "BRIDGE_VAULT_KEY is not set (env.sops)"
# printf is a builtin, so the key reaches no command line here or below.
[ "$(printf '%s' "$BRIDGE_VAULT_KEY" | base64 -d 2>/dev/null | wc -c)" = 32 ] ||
  fail "BRIDGE_VAULT_KEY is not base64 of 32 bytes"

umask 077
mkdir -p "$SCRATCH"/home "$SCRATCH"/tmp "$SCRATCH"/gnupg "$SCRATCH"/pass "$SCRATCH"/logs "$SCRATCH"/updates
export HOME="$SCRATCH/home" TMPDIR="$SCRATCH/tmp"
export GNUPGHOME="$SCRATCH/gnupg" PASSWORD_STORE_DIR="$SCRATCH/pass"
export XDG_CONFIG_HOME="$STATE/config" XDG_DATA_HOME="$STATE/data" XDG_CACHE_HOME="$STATE/cache"

# The keychain: a gpg key and a pass store made fresh on every start, on
# tmpfs. The key is unprotected because nothing outlives the container; what
# protects the vault at rest is that its key is only ever in env.sops. It is
# the only key in the keyring, so trust it outright: no trustdb chatter.
printf '%s\n' quiet 'trust-model always' >"$GNUPGHOME/gpg.conf"
gpg --batch --quiet --pinentry-mode loopback --passphrase '' \
  --quick-gen-key 'proton-bridge keychain <keychain@localhost>' default default never ||
  fail "could not make the keychain's gpg key"
fpr=$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1 == "fpr" { print $10; exit }')
[ -n "$fpr" ] || fail "the keychain's gpg key has no fingerprint"
pass init "$fpr" >/dev/null || fail "pass init"

# The item exactly as Bridge's keychain writes it (pkg/keychain: ServerURL
# protonmail/bridge-v3/users/<name>, Username <name>, Secret base64(key)),
# through the docker-credential-helpers `pass` backend Bridge itself links —
# the same code on both sides, so the layout cannot drift between them.
url=protonmail/bridge-v3/users/bridge-vault-key
printf '{"ServerURL":"%s","Username":"bridge-vault-key","Secret":"%s"}' "$url" "$BRIDGE_VAULT_KEY" |
  docker-credential-pass store || fail "could not store the vault key"
unset BRIDGE_VAULT_KEY
printf '%s' "$url" | docker-credential-pass get >/dev/null || fail "could not read the vault key back"

# Logs and downloaded updates live on tmpfs. Logs: even at warn they are
# Bridge's to write as it likes, and at info they would carry the vault's AES
# key. Updates: this build has no launcher to run them, so they are only disk.
bridge_data="$XDG_DATA_HOME/protonmail/bridge-v3"
mkdir -p "$bridge_data"
for d in logs updates; do
  [ -L "$bridge_data/$d" ] || rm -rf "${bridge_data:?}/$d"
  ln -sfn "$SCRATCH/$d" "$bridge_data/$d"
done

case $mode in
run)
  BRIDGE_BIN=$(command -v protonmail-bridge)
  export BRIDGE_BIN STATUS_FILE BRIDGE_PLATFORM
  exec bridge-supervisor
  ;;
cli) exec protonmail-bridge --cli --log-level warn ;;
esac
