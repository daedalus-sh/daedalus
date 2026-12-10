# fleet-nightly-reboot — reboot the box, unattended, onto the generation
# installed for the next boot. The timer (upgrade-guard.nix) fires it once a
# night; upgrade-guard.nix sets STATE_DIR, LOCKFILE, PROFILE and
# BLOCKING_CHECKS ahead of this body, and HOST_CHECKS names the host's own.
#
# The order:
#   1. fleet-upgrade-preflight. Only the checks in BLOCKING_CHECKS and the
#      host's own decide: a failed unit or a missing container is something
#      a reboot may well fix, a degraded pool or a full ESP is not. A host
#      check that fails (somebody is playing) puts the reboot off to the
#      next night without a word; any other blocking failure fails this
#      unit, which is what the box's alerts read.
#   2. The rebuild lock, so no Apply or updater is cut in half.
#   3. Arm upgrade-selfcheck, unattended (selfcheck.sh): the generation the
#      profile names is booted once, with the bootloader's persistent default
#      on an entry that is known to boot, and the selfcheck commits the
#      default when the boot passes, or reboots back when it does not.
#   4. Reboot.

if [ "$(id -u)" -ne 0 ]; then
  echo "fleet-nightly-reboot: run as root" >&2
  exit 2
fi

if [ -e "$STATE_DIR/armed" ]; then
  echo "fleet-nightly-reboot: an upgrade boot is already armed ($STATE_DIR/armed); leaving it to whoever armed it" >&2
  exit 1
fi

target="$(readlink -f "$PROFILE")"
booted="$(readlink -f /run/booted-system)"

report="$(fleet-upgrade-preflight --target "$target" 2>&1 || true)"
echo "$report"

blocked=""
deferred=""
while read -r verdict name _; do
  [ "$verdict" = FAIL ] || continue
  case " $HOST_CHECKS " in
  *" $name "*)
    deferred="$deferred $name"
    continue
    ;;
  esac
  case " $BLOCKING_CHECKS " in
  *" $name "*) blocked="$blocked $name" ;;
  esac
done <<<"$report"

if [ -n "$blocked" ]; then
  echo "fleet-nightly-reboot: not rebooting, the preflight failed on:$blocked" >&2
  exit 1
fi
if [ -n "$deferred" ]; then
  echo "fleet-nightly-reboot: put off to the next night by:$deferred"
  exit 0
fi

exec 9>"$LOCKFILE"
if ! flock -n 9; then
  echo "fleet-nightly-reboot: a rebuild holds $LOCKFILE; not rebooting under it" >&2
  exit 1
fi

# The boot entries that exist on the ESP, newest first, each with the
# toplevel its `init=` names. One the loader only remembers (the entry this
# system booted from, pruned since) has no options and is left out.
entries="$(bootctl list --json=short 2>/dev/null |
  jq -r '.[] | select(.options != null) | (.options | capture("init=(?<t>[^ ]+)/init")? ) as $c | select($c != null) | "\(.id) \($c.t) \(.isSelected)"')"

entry_of() {
  awk -v t="$1" '$2 == t { print $1; exit }' <<<"$entries"
}

new_entry="$(entry_of "$target")"
if [ -z "$new_entry" ]; then
  echo "fleet-nightly-reboot: no boot entry names $target; was it installed with \`nixos-rebuild boot\` or \`switch\`?" >&2
  exit 1
fi

if [ "$target" = "$booted" ]; then
  # Nothing new: the same generation boots again, and the selfcheck says
  # whether it came back whole. There is nothing older to fall back to that
  # this boot is not already, so the default stays where it is.
  bootctl set-default "" >/dev/null 2>&1
  echo "fleet-nightly-reboot: rebooting onto the running generation ($new_entry)"
else
  # The way back: the entry this system booted from, or, when the ESP no
  # longer holds it, the newest entry older than the new one.
  fallback="$(awk '$3 == "true" { print $1; exit }' <<<"$entries")"
  if [ -z "$fallback" ] || [ "$fallback" = "$new_entry" ]; then
    fallback="$(awk -v n="$new_entry" 'seen { print $1; exit } $1 == n { seen = 1 }' <<<"$entries")"
  fi
  if [ -z "$fallback" ]; then
    echo "fleet-nightly-reboot: no older boot entry to fall back to; not rebooting" >&2
    exit 1
  fi
  bootctl set-default "$fallback" >/dev/null 2>&1
  bootctl set-oneshot "$new_entry" >/dev/null 2>&1
  echo "fleet-nightly-reboot: booting $new_entry once, $fallback is the way back"
fi

printf '%s\nunattended\n' "$target" >"$STATE_DIR/armed"
sync
systemctl reboot
