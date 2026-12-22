# shellcheck shell=bash
# daedalus-access-repair: the way back when the controller refuses to start
# because its database and the enrollment witness disagree (recovery.nix;
# the steps are agent/src/controller/access_repair.rs). Three ways there:
# a write the power cut off left `pending` behind; the database was restored
# from a snapshot; the disk under /var/lib is new and holds neither the
# witness nor the host's record.
#
# It says what is wrong, lists who and what the database lets in, and on a
# typed `repair` signs everyone out, ends every open invitation and one-time
# code and writes one fresh matching stamp. It revokes no person or machine
# and cannot know which had been revoked after the database was written: that
# is what the list is for. Safe to run again after an interruption.
#
# Parameters: those of access-agent.sh.

if [ $# != 0 ]; then
  echo "usage: daedalus-access-repair (no arguments)" >&2
  exit 2
fi
if [ "$(id -u)" != 0 ] || [ ! -t 0 ] || [ ! -t 1 ]; then
  echo "run this with sudo, in a terminal" >&2
  exit 1
fi

authority="" witness=""
for setting in "${BINDING[@]}"; do
  case "$setting" in
  DAEDALUS_ENROLLMENT_AUTHORITY=*) authority=${setting#*=} ;;
  DAEDALUS_ENROLLMENT_WITNESS=*) witness=${setting#*=} ;;
  esac
done
if [ -z "$authority" ] || [ -z "$witness" ]; then
  echo "enrollment is not the controller's on this host: there is no witness to repair" >&2
  exit 1
fi

# Restart=always: a controller between two failed starts is not stopped.
stopped() {
  case "$(systemctl show -p ActiveState --value daedalus-controller.service)" in
  inactive | failed) ;;
  *)
    echo "the controller is not stopped. Run: systemctl stop daedalus-controller" >&2
    exit 1
    ;;
  esac
}

stopped
if [ ! -e "$witness" ]; then
  install -d -m 0700 -o "$OPERATOR" -g "$(id -g "$OPERATOR")" "$witness"
fi
if why=$(access_agent repair check 2>&1); then
  echo "Nothing to repair: the database and the witness agree."
  exit 0
fi
printf 'What is wrong: %s\n\n' "$why"
access_agent repair list
cat <<'TEXT'

Compare this list with what you remember. The repair cannot tell which of
these had been removed: note them now, and remove them again once you are
signed in.

It signs everyone out and ends every open invitation, setup code and console
code. People, machines and phones stay as listed. Passwords and recovery keys
stay as this database has them, so an older one brings back the older ones.

TEXT
read -r -p "Type repair to go on: " answer
if [ "$answer" != repair ]; then
  echo "nothing changed" >&2
  exit 1
fi
stopped

if [ ! -e "$authority/record" ]; then
  # Root's to write: the operator's process only says what goes in it.
  install -d -m 0755 -o root -g root "$(dirname "$authority")" "$authority"
  new=$(mktemp "$authority/.record.XXXXXX")
  trap 'rm -f -- "$new"' EXIT
  access_agent repair record >"$new"
  chmod 0644 "$new"
  sync "$new"
  mv -T -- "$new" "$authority/record"
  sync "$authority"
fi
access_agent repair seal
cat <<TEXT

Repaired. Next:
  1. systemctl start daedalus-controller
  2. Sign in at $SITE/access/sign-in with your password.
  3. Remove again whoever and whatever the list shows that you had removed.
TEXT
