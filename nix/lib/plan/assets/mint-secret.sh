# shellcheck shell=bash
# A secret the box makes for an app, once, as a dotenv file of one line.
# Parameters, from the wrapper in ../nixos.nix: FILE, VARIABLE, OWNER, GROUP.
# Rotate it by deleting FILE and restarting the app's container.

[ -s "$FILE" ] && exit 0

install -d -m 0700 -o "$OWNER" -g "$GROUP" "$(dirname "$FILE")"
umask 077
tmp=$(mktemp "$FILE.XXXXXX")
printf '%s=%s\n' "$VARIABLE" "$(openssl rand -hex 32)" >"$tmp"
chown "$OWNER:$GROUP" "$tmp"
mv "$tmp" "$FILE"
