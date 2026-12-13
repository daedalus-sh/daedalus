# units-failed — every failed unit, in the system manager and in the
# operator's user manager (where the rootless containers' own scopes live).
# Set ahead: USER_NAME.

out=$(systemctl --failed --plain --no-legend --full | awk 'NF { print $1 }')
user_out=$(systemctl --user -M "$USER_NAME@" --failed --plain --no-legend --full 2>/dev/null |
  awk 'NF { print "user:" $1 }' || true)

all=$(printf '%s\n%s\n' "$out" "$user_out" | grep -v '^$' || true)
[ -z "$all" ] && exit 0
printf '%s\n' "$all"
exit 1
