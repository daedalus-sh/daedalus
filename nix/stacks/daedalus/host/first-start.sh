# shellcheck shell=bash
# daedalus-first-start: root's half of a new box making its own enrollment
# authority, before every start of the controller (enrollment.nix; the steps
# and the reasons are agent/src/controller/first_start.rs). On a box that has
# one it only checks. A refusal stops the controller, with the reason in its
# log.
#
# The marker is what makes a cut-off first start safe to finish: it is made
# only when nothing of the enrollment exists, and is gone from the disk before
# the controller first runs, so while it stands nobody was ever let in.
#
# Parameters: those of access-agent.sh, and AUTHORITY (the record's directory).

state=$(access_agent first-start check)
case "$state" in
ready) exit 0 ;;
begin | resume) ;;
*)
  echo "first-start: unexpected answer from the agent" >&2
  exit 1
  ;;
esac

parent=$(dirname "$AUTHORITY")
marker=$parent/first-start
install -d -m 0755 -o root -g root "$parent" "$AUTHORITY"
if [ "$state" = begin ]; then
  echo "new box: making its enrollment authority"
  : >"$marker"
  sync "$marker" "$parent"
else
  echo "finishing the first start that was cut off"
fi

if [ ! -e "$AUTHORITY/record" ]; then
  # Root's to write: the operator's process only says what goes in it.
  new=$(mktemp "$AUTHORITY/.record.XXXXXX")
  trap 'rm -f -- "$new"' EXIT
  access_agent first-start record >"$new"
  chmod 0644 "$new"
  sync "$new"
  mv -T -- "$new" "$AUTHORITY/record"
  sync "$AUTHORITY"
fi
access_agent first-start found
rm -- "$marker"
sync "$parent"
echo "enrollment authority ready"
