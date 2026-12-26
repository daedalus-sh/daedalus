# units-failed — every failed unit, in the system manager and in the user
# managers of the operator and of the account the apps run as (where the
# rootless containers' own scopes live).
# Set ahead: USER_NAMES, separated by spaces.

all=$({
  systemctl --failed --plain --no-legend --full | awk 'NF { print $1 }'
  for name in $USER_NAMES; do
    systemctl --user -M "$name@" --failed --plain --no-legend --full 2>/dev/null |
      awk 'NF { print "user:" $1 }' || true
  done
})
[ -z "$all" ] && exit 0
printf '%s\n' "$all"
exit 1
