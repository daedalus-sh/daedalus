#!/bin/bash
# What there is on this Mac, before Daedalus and after it went. It only reads.
#
#   sudo agent/macos/before-after.sh look before     on the Mac without Daedalus
#     install, open the window, join a home, run an app, build once
#   sudo daedalus-agent uninstall everything --sure
#   sudo agent/macos/before-after.sh look after
#   agent/macos/before-after.sh compare before after
#
# The lists hold the names of your files: they stay in /tmp/before-after here,
# and are yours to remove. With Full Disk Access for the terminal (System
# Settings, Privacy) it sees all of it; without, it says what it could not.
# After "keep-data" the same, and what `compare` shows is what was kept.
set -u
all=/tmp/before-after

look() {
  [ "$(id -u)" = 0 ] || { echo "run it with sudo" >&2; exit 1; }
  out=$all/$1
  mkdir -p "$out"
  chmod 700 "$all"
  # Every file outside macOS itself. Its own busy folders are left out.
  find -x /Applications /Library /Users /private/etc /private/var /usr/local /opt \
    \( -path /private/var/folders -o -path /private/var/db -o -path /private/var/vm \
    -o -path "$all" -o -path '/Users/*/Library/Caches/com.apple.*' \
    -o -path '/Users/*/Library/Biome' -o -path '/Users/*/Library/Metadata' \) -prune \
    -o -print 2>"$out/not-seen" | LC_ALL=C sort >"$out/files"
  cp /private/etc/hosts "$out/hosts"
  {
    launchctl list | awk '{print "system", $3}'
    for home in /Users/*; do
      uid=$(stat -f %u "$home")
      [ "$uid" -gt 500 ] && launchctl asuser "$uid" launchctl list 2>/dev/null | awk -v u="$uid" '{print u, $3}'
    done
  } | grep -v ' com\.apple\.\| application\.' | LC_ALL=C sort -u >"$out/jobs"
  dscl . -list /Users | LC_ALL=C sort >"$out/accounts"
  ps -axo user=,comm= | grep -v ' /System/\| /usr/libexec/\| /usr/sbin/' | LC_ALL=C sort -u >"$out/programs"
  mount | LC_ALL=C sort >"$out/mounts"
  pfctl -sr >"$out/firewall" 2>/dev/null
  /usr/libexec/ApplicationFirewall/socketfilterfw --listapps >>"$out/firewall" 2>/dev/null
  { ifconfig -l | tr ' ' '\n'; netstat -an -p tcp | awk '/LISTEN/ {print $4}'; } | LC_ALL=C sort -u >"$out/network"
  # Items in System Settings, Login Items.
  sfltool dumpbtm 2>/dev/null | grep -E 'Identifier|Name:' | LC_ALL=C sort -u >"$out/login-items"
  echo "$(wc -l <"$out/files") files listed; $(wc -l <"$out/not-seen") places not seen"
}

compare() {
  ours='[Dd]aedalus'
  for what in files hosts jobs accounts programs mounts firewall network login-items; do
    changed=$(diff "$all/$1/$what" "$all/$2/$what" | grep '^[<>]')
    [ -n "$changed" ] || { echo "$what: the same"; continue; }
    echo "$what:"
    echo "$changed" | grep "$ours" | sed 's/^/  OURS  /'
    echo "$changed" | grep -v "$ours" | head -200 | sed 's/^/  other /'
  done
  echo "Nothing may say OURS after \"everything\". Read the others: programs you used in between write files too."
}

case "${1:-}" in
  look) [ -n "${2:-}" ] && look "$2" ;;
  compare) [ -n "${3:-}" ] && compare "$2" "$3" ;;
  *) sed -n '2,14p' "$0" ;;
esac
