# Restart the box: the root helper's `reboot` verb (stacks/daedalus
# root-helper.nix). The helper starts this unit and streams what it
# prints; its outcome entry (host/lib.sh `outcome`) is the answer.
#
# There is deliberately no poweroff, halt or shutdown here, nor a verb for
# one in the helper's table: the operator's rule is that this machine is never
# turned OFF from a browser, because the way back on is physical and the
# browser is usually not in the house. A verb that does not exist is reachable
# neither by a mistake in the app nor by a compromised controller.
#
# Every decision is `daedalus-agent planned-restart`'s
# (agent/src/controller/image_update/restart.rs): it refuses while an apply
# or a nixos-rebuild runs or another rebuild holds the lock, holds that lock
# until systemd has the reboot job, and calls back here for the one effect it
# leaves to the host. No replay guard: nothing starts this unit but the
# helper — no path unit re-fires it at boot.

set -euo pipefail

case "${1-}" in
"") exec daedalus-agent planned-restart "$0" "$LOCKFILE" ;;
# Every container stops and starts again: hold back the alerts that sets off
# (host/grafana-lib.sh), for the boot, the rules' `for` and the 5xx rule's
# ten-minute sum. Grafana keeps silences in its database, so this one
# outlives the reboot it covers.
--quiet-restart)
  quiet_begin reboot "daedalus reboot: planned restarts" 20
  exit 0
  ;;
*) exit 2 ;;
esac
