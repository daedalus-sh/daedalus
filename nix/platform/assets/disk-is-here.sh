# Before an app starts: is each folder it needs on the disk it was on?
# PLACES is one `folder<TAB>disk` per line. What it prints is for a person.
missing=0
while IFS=$'\t' read -r folder disk; do
  [ -n "$folder" ] || continue
  # The nearest directory there is: an unmounted disk may leave none.
  at=$folder
  while [ ! -d "$at" ]; do at=$(dirname "$at"); done
  id=$(findmnt -no UUID -T "$at" || true)
  [ -n "$id" ] || id=$(findmnt -no SOURCE -T "$at" || true)
  if [ "$id" != "$disk" ]; then
    echo "Waiting for the disk with $folder. Connect it, and the app starts by itself."
    missing=1
  elif [ ! -d "$folder" ]; then
    echo "The disk is here, but the folder $folder is not on it. Put it back, and the app starts by itself."
    missing=1
  fi
done <<<"$PLACES"
exit "$missing"
