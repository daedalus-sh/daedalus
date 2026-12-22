# shellcheck shell=bash
# daedalus-access-setup: the host's half of the first-owner ceremony for the
# controller's own browser sign-in (wave 6.4.2, access.nix). Prints a code
# that works once, for ten minutes, at SITE/access/setup; refused once the
# site has an owner. Being able to run this on the host IS the proof: the
# code is minted into the controller's store, which only the operator (and
# root) can open. Nothing in the browser can mint one.
#
# Parameters: those of access-agent.sh.

echo "Enter the code below at $SITE/access/setup" >&2
access_agent setup
