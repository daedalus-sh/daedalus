# shellcheck shell=bash
# fleet-runner: how this machine carries out its plan (lib/plan), and the
# only thing in the engine that runs `nixos-rebuild`. The Apply, the updaters,
# fleet-apply and the weekly upgrade call it. It decides nothing: which verb,
# when, and what a failure means are the caller's.
#
#   plan FLAKE#HOST               the machine's document, JSON on stdout
#   check FLAKE                   build it; nothing changes. A plan with a
#                                 field this runner does not support stops here
#   apply switch|test|boot FLAKE  make the built system live, or the next boot
#   observe                       the units that are down now, a JSON list
#   undo switch|test FLAKE        make the previous files live again
#
# `--engine DIR`, first, takes the engine from DIR and leaves the lock alone.

usage() {
  echo "usage: fleet-runner [--engine DIR] plan|check FLAKE | apply switch|test|boot FLAKE | undo switch|test FLAKE | observe" >&2
  exit 2
}

flags=()
if [ "${1-}" = --engine ]; then
  [ -n "${2-}" ] || usage
  flags=(--override-input daedalus "path:$2" --no-write-lock-file)
  shift 2
fi

case "$#:${1-}:${2-}" in
2:plan:*\#*)
  host="\"${2##*#}\""
  exec nix eval --json "${2%#*}#nixosConfigurations.$host.config.fleet.plans.$host" "${flags[@]}"
  ;;
2:check:*) exec nixos-rebuild build --flake "$2" "${flags[@]}" ;;
3:apply:switch | 3:apply:test | 3:apply:boot | 3:undo:switch | 3:undo:test)
  exec nixos-rebuild "$2" --flake "$3" "${flags[@]}"
  ;;
1:observe:)
  # Failed, or a container between two deaths (`Restart=always` waits 15 s,
  # lib/fleet-lib.nix). A systemctl that fails is no answer, never "none".
  units="$(systemctl list-units --all --plain --no-legend --state=failed,auto-restart,auto-restart-queued)"
  awk '{print $1}' <<<"$units" | jq -Rcn '[inputs | select(. != "")]'
  ;;
*) usage ;;
esac
