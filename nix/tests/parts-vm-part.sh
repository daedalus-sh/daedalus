#!/bin/sh
# One part of the app in parts-vm.nix. Each takes its time to answer, so that
# starting in the wrong order shows.
mkdir -p /www
case $1 in
rows)
  [ -e /data/rows ] || date +%s%N >/data/rows
  sleep 4
  exec httpd -f -p 5432 -h /data
  ;;
quick)
  # Deaf to a stop: only its own time ends it.
  trap '' TERM
  printf '%s\n' "$@" >/www/arguments
  httpd -p 6379 -h /www
  sleep 4
  touch /www/ready
  while :; do sleep 1; done
  ;;
page)
  # Once, at the start: what is not there now is never asked again.
  {
    wget -qO- "$ROWS/rows" && wget -qO- "$QUICK/ready" && echo both
  } >/www/first 2>&1
  echo page >/www/index.html
  exec httpd -f -p 8080 -h /www
  ;;
silent) exec sleep 86400 ;;
esac
