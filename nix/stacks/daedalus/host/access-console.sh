# shellcheck shell=bash
# daedalus-access-console: a console code from a terminal on the box (wave
# 6.4.4, recovery.nix), for an owner who lost every device and their
# recovery key but still reaches the box: an SSH session, or a shell at its
# own screen. Being able to run this here IS the proof, as with
# daedalus-access-setup. Any earlier console code stops working.

if [ $# != 0 ]; then
  echo "usage: daedalus-access-console (no arguments)" >&2
  exit 2
fi
access_agent console
