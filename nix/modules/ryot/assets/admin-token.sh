# shellcheck shell=bash
# Generate Ryot's SERVER_ADMIN_ACCESS_TOKEN, once. Parameters, from the
# wrapper in stacks/ryot/ryot.nix: FILE, OWNER, GROUP.
#
# Ensure-exists, never rewritten: rotating it is deleting the file and
# restarting podman-ryot, an operator's act.

[ -s "$FILE" ] && exit 0

install -d -m 0700 -o "$OWNER" -g "$GROUP" "$(dirname "$FILE")"
umask 077
TMP=$(mktemp "$FILE.XXXXXX")
printf 'SERVER_ADMIN_ACCESS_TOKEN=%s\n' "$(openssl rand -hex 32)" >"$TMP"
chown "$OWNER:$GROUP" "$TMP"
chmod 0600 "$TMP"
mv "$TMP" "$FILE"
