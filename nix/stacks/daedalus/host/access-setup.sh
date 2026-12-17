# shellcheck shell=bash
# daedalus-access-setup: the host's half of the first-owner ceremony for the
# controller's own browser sign-in (wave 6.4.2, access.nix). Prints a code
# that works once, for ten minutes, at SITE/access/setup; refused once the
# site has an owner. Being able to run this on the host IS the proof: the
# code is minted into the controller's store, which only the operator (and
# root) can open. Nothing in the browser can mint one.
#
# Parameters: STORE (the controller's store), OPERATOR (who owns it), SITE
# (the control plane's origin).

setup=(env DAEDALUS_CONTROLLER_STORE="$STORE" DAEDALUS_WEB_SIGNIN=alongside
  daedalus-agent access setup)

echo "Enter the code below at $SITE/access/setup" >&2
if [ "$(id -un)" = "$OPERATOR" ]; then
  "${setup[@]}"
elif [ "$(id -u)" -eq 0 ]; then
  # The store is the operator's: open it as them, never as root, so the
  # file keeps its owner.
  setpriv --reuid="$OPERATOR" --regid="$(id -g "$OPERATOR")" --init-groups -- \
    "${setup[@]}"
else
  echo "run this as $OPERATOR, or with sudo" >&2
  exit 1
fi
