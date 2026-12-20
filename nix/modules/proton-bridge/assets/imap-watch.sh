# Restart Bridge when its IMAP listener stops answering logins.
#
# The wrapper sets STATUS_FILE, UNIT and STATE_DIR. The signal is the
# supervisor's own five-minute mailbox read (status.json): a read that got a
# connection and then no answer to LOGIN, with the last good read more than
# WEDGED_AFTER seconds old. A refused connection is not counted: Bridge closes
# its listeners while Proton's API is unreachable and reopens them by itself.
#
# Three restarts without a good read in between and this exits 1, once, which
# mails the operator; after that it only logs, until a read succeeds.
WEDGED_AFTER=900
MAX_RESTARTS=3
count_file="$STATE_DIR/restarts"

[ -r "$STATUS_FILE" ] || exit 0

wedged=$(jq -r --argjson limit "$WEDGED_AFTER" '
  [ .users[]?
    | select(.mailbox.error // "" | test("^login: .*(connection closed|i/o timeout)"))
    | select((now - (.mailbox.readAt | sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601)) > $limit)
  ] | length' "$STATUS_FILE")

if [ "$wedged" = 0 ]; then
  rm -f "$count_file"
  exit 0
fi

n=0
[ -r "$count_file" ] && n=$(cat "$count_file")

if [ "$n" -ge "$MAX_RESTARTS" ]; then
  if [ "$n" -eq "$MAX_RESTARTS" ]; then
    echo $((n + 1)) >"$count_file"
    echo "Bridge's IMAP still answers no login after $MAX_RESTARTS restarts; giving up until a read succeeds" >&2
    exit 1
  fi
  echo "Bridge's IMAP is still wedged; not restarting again"
  exit 0
fi

echo $((n + 1)) >"$count_file"
echo "Bridge's IMAP has answered no login for over $((WEDGED_AFTER / 60)) minutes; restarting $UNIT (restart $((n + 1)) of $MAX_RESTARTS)"
systemctl restart "$UNIT"
