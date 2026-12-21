# shellcheck shell=bash
# daedalus-console-print: the root unit behind "Show a code on the box's
# screen" on /access/recover (wave 6.4.4, recovery.nix). A fresh browser's
# request only touched the controller's request file; this mints the code
# and writes it on the box's own console (TTY), where only someone standing
# at the box reads it. The code never reaches the journal: it is held in a
# variable and written to the terminal device alone.
#
# Parameters: those of console-code.sh, and TTY.

if ! text=$(mint); then
  echo "no console code minted (see the lines above)" >&2
  exit 1
fi
printf '%s' "$text" >"$TTY"
unset text
echo "printed a console code on $TTY; any earlier one no longer works"
