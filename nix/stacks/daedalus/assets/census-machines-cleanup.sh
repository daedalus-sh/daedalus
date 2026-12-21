# census-machines-cleanup — no machine that left still holds a token or a
# tunnel. Where this host's enrollment is not the controller's (no witness),
# nothing removes them any more: the controller lists each one it could not
# remove in $OWED (machines_owner/tail.rs `owe_cleanup`), one line per
# machine here, red until the line is gone. An absent file is green.
# Set ahead: OWED.

[ -e "$OWED" ] || exit 0
out=$(jq -r 'to_entries[] | select(.value | length > 0)
  | "\(.key)\tleft, still holding its \(.value | join(" and "))"' "$OWED")
[ -z "$out" ] && exit 0
printf '%s\n' "$out"
exit 1
